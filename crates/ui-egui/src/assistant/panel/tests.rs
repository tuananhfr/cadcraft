use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use cadcraft_engine::Session;
use craft_ui::docking::{Placement, Zone};
use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::{Value, json};

use super::*;
use crate::Services;
use crate::assistant::model::{
    Agent, Approval, ApprovalDecision, CheckReport, CheckRow, CheckStatus, DelegateCard, DelegateStatus, DelegateTask, FieldKind, FormCard,
    FormField, FormState, IndependentCheck, Ledger, LedgerCheck, LedgerCheckStatus, LedgerWrite, Project, ProjectChoice, ReadOnly, SearchHit,
    StepStatus, TabChat, Upload, UploadStatus, Verdict,
};
use crate::menus::Entry;
use crate::picore::{PicoreHost, Status};

#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) link: Cell<ChatLink>,
    chats: RefCell<Vec<ChatSummary>>,
    current: RefCell<Option<Conversation>>,
    agents: RefCell<AgentChoice>,
    projects: RefCell<ProjectChoice>,
    files: RefCell<HashMap<String, FileFetch>>,
    retried: RefCell<Vec<String>>,
    copies: RefCell<Vec<(String, String)>>,
    sent: RefCell<Vec<String>>,
    pointings: RefCell<Vec<Option<Value>>>,
    sent_files: RefCell<Vec<Vec<String>>>,
    pub(crate) uploads: RefCell<Vec<(String, Arc<[u8]>)>>,
    pub(crate) upload_states: RefCell<HashMap<u64, Upload>>,
    pub(crate) forgotten: RefCell<Vec<u64>>,
    opened: RefCell<Vec<Option<String>>>,
    cards: RefCell<Vec<Value>>,
    actions: RefCell<Vec<Value>>,
    catalog: RefCell<(Option<Vec<Value>>, bool, Option<String>)>,
    catalog_loads: Cell<usize>,
    created: RefCell<Vec<(String, String, Value)>>,
    created_files: RefCell<Vec<Vec<Value>>>,
    stops: Cell<usize>,
    decisions: RefCell<Vec<(String, ApprovalDecision)>>,
    take_overs: Cell<usize>,
    pub(crate) forms: RefCell<Vec<(String, Value)>>,
    pub(crate) form_states: RefCell<HashMap<String, FormState>>,
    renamed: RefCell<Vec<(String, String)>>,
    deleted: RefCell<Vec<String>>,
    searches: RefCell<Vec<String>>,
    hits: RefCell<Option<Vec<SearchHit>>>,
    reloads: Cell<usize>,
    tab_chats: RefCell<Vec<(u64, TabChat)>>,
    auto_checks: RefCell<Vec<bool>>,
    check_runs: Cell<usize>,
    fixes: Cell<usize>,
}

impl AssistantHost for Fake {
    fn task_cards(&self) -> (Vec<Value>, bool) {
        (self.cards.borrow().clone(), false)
    }
    fn task_action(&self, action: Value) {
        self.actions.borrow_mut().push(action);
    }
    fn task_catalog(&self) -> (Option<Vec<Value>>, bool, Option<String>) {
        self.catalog.borrow().clone()
    }
    fn load_task_catalog(&self) {
        self.catalog_loads.set(self.catalog_loads.get() + 1);
    }
    fn create_task(&self, catalog_id: &str, request: &str, values: Value) {
        self.created.borrow_mut().push((catalog_id.to_owned(), request.to_owned(), values));
        self.catalog.borrow_mut().1 = true;
    }
    fn create_task_with_files(&self, catalog_id: &str, request: &str, values: Value, files: Vec<Value>) {
        self.created_files.borrow_mut().push(files);
        self.create_task(catalog_id, request, values);
    }
    fn state(&self) -> ChatLink {
        self.link.get()
    }
    fn chats(&self) -> Vec<ChatSummary> {
        self.chats.borrow().clone()
    }
    fn reload_chats(&self) {
        self.reloads.set(self.reloads.get() + 1);
    }
    fn tab_chats(&self) -> Vec<(u64, TabChat)> {
        self.tab_chats.borrow().clone()
    }
    fn current(&self) -> Option<Conversation> {
        self.current.borrow().clone()
    }
    fn open_chat(&self, id: Option<&str>) {
        self.opened.borrow_mut().push(id.map(str::to_owned));
    }
    fn send(&self, text: &str, pointing: Option<Value>, files: &[String]) {
        self.sent.borrow_mut().push(text.to_owned());
        self.pointings.borrow_mut().push(pointing);
        self.sent_files.borrow_mut().push(files.to_vec());
    }
    fn upload(&self, name: &str, bytes: Arc<[u8]>) -> u64 {
        let mut uploads = self.uploads.borrow_mut();
        uploads.push((name.to_owned(), bytes));
        uploads.len() as u64
    }
    fn upload_state(&self, key: u64) -> Option<Upload> {
        self.upload_states.borrow().get(&key).cloned()
    }
    fn forget_upload(&self, key: u64) {
        self.forgotten.borrow_mut().push(key);
    }
    fn stop(&self) {
        self.stops.set(self.stops.get() + 1);
    }
    fn approve(&self, approval_id: &str, decision: ApprovalDecision) {
        self.decisions.borrow_mut().push((approval_id.to_owned(), decision));
    }
    fn agents(&self) -> AgentChoice {
        self.agents.borrow().clone()
    }
    fn select_agent(&self, _id: &str) {}
    fn projects(&self) -> ProjectChoice {
        self.projects.borrow().clone()
    }
    fn select_project(&self, _id: Option<&str>) {}
    fn save_version(&self) {}
    fn can_save_version(&self) -> bool {
        false
    }
    fn file(&self, file_id: &str) -> FileFetch {
        self.files.borrow().get(file_id).cloned().unwrap_or(FileFetch::Pending)
    }
    fn retry_file(&self, file_id: &str) {
        self.retried.borrow_mut().push(file_id.to_owned());
        self.files.borrow_mut().remove(file_id);
    }
    fn local_copy(&self, file_id: &str, name: &str) -> Result<std::path::PathBuf, String> {
        self.copies.borrow_mut().push((file_id.to_owned(), name.to_owned()));
        Err("không có thư mục tạm".to_owned())
    }
    fn take_over(&self) {
        self.take_overs.set(self.take_overs.get() + 1);
    }
    fn submit_form(&self, instance_id: &str, values: Value) {
        self.forms.borrow_mut().push((instance_id.to_owned(), values));
    }
    fn form_state(&self, instance_id: &str) -> FormState {
        self.form_states.borrow().get(instance_id).cloned().unwrap_or_default()
    }
    fn rename_chat(&self, id: &str, title: &str) {
        self.renamed.borrow_mut().push((id.to_owned(), title.to_owned()));
    }
    fn delete_chat(&self, id: &str) {
        self.deleted.borrow_mut().push(id.to_owned());
    }
    fn search(&self, query: &str) {
        if query.is_empty() {
            *self.hits.borrow_mut() = None;
        } else {
            self.searches.borrow_mut().push(query.to_owned());
        }
    }
    fn search_results(&self) -> Option<Vec<SearchHit>> {
        self.hits.borrow().clone()
    }
    fn set_auto_check(&self, on: bool) {
        self.auto_checks.borrow_mut().push(on);
    }
    fn run_check(&self) {
        self.check_runs.set(self.check_runs.get() + 1);
    }
    fn fix_failed(&self) {
        self.fixes.set(self.fixes.get() + 1);
    }
}

struct Picore;

impl PicoreHost for Picore {
    fn status(&self) -> Status {
        Status::Off
    }
    fn server(&self) -> String {
        "https://pi-core.example/".into()
    }
    fn connect(&self, _server: &str) {}
    fn disconnect(&self) {}
}

/// Online, one agent with the UbotCAD tools, and an empty chat `c1` open.
pub(crate) fn online() -> Rc<Fake> {
    let fake = Rc::new(Fake::default());
    fake.link.set(ChatLink::Online);
    *fake.agents.borrow_mut() =
        AgentChoice { agents: vec![Agent { id: "a1".into(), name: "Kiến trúc".into() }], selected: Some("a1".into()), loaded: true };
    *fake.current.borrow_mut() = Some(Conversation { id: Some("c1".into()), ..Conversation::default() });
    fake
}

pub(crate) fn app_with(fake: &Rc<Fake>) -> CadApp {
    let host: Rc<dyn AssistantHost> = fake.clone();
    CadApp::new(Session::empty(), Services { assistant: Some(host), picore: Some(Rc::new(Picore)), ..Services::default() })
}

fn harness(app: CadApp, width: f32) -> Harness<'static, CadApp> {
    let mut h = Harness::builder().with_size(vec2(width, 640.0)).build_ui_state(|ui, app: &mut CadApp| body(app, ui), app);
    h.run_steps(3);
    h
}

fn disabled(h: &Harness<'_, CadApp>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

fn view_item(app: &CadApp) -> bool {
    let tree = crate::menus::tree(app);
    tree.iter()
        .filter(|(menu, _)| menu == "View")
        .flat_map(|(_, entries)| entries)
        .any(|entry| matches!(entry, Entry::Item { id, .. } if id == COMMAND))
}

#[test]
fn assistant_panel_is_on_demand_and_docks_right() {
    assert_eq!(Panel::Assistant.id(), "assistant");
    assert_eq!(Panel::parse("assistant"), Ok(Panel::Assistant));
    assert_eq!(serde_json::from_value::<Panel>(json!("assistant")).ok(), Some(Panel::Assistant));
    assert_eq!(Panel::Assistant.label(), "PI CAD", "pi-core's default name before a frame has read the agent's");
    assert!(Panel::ON_DEMAND.contains(&Panel::Assistant));
    assert!(!Panel::ALL.contains(&Panel::Assistant));
    assert!(!view_item(&CadApp::new(Session::empty(), Services::default())), "the web and builds without pi-core have no item");

    let fake = online();
    let mut app = app_with(&fake);
    assert!(view_item(&app));
    assert!(!app.ui.docking.layout.contains(&Panel::Assistant), "not in the default arrangement");
    app.run(COMMAND, Value::Null).unwrap();
    assert!(app.ui.docking.layout.contains(&Panel::Assistant));
    assert!(app.ui.docking.layout.floating.is_empty());
    assert_eq!(app.ui.docking.layout.location(&Panel::Assistant).unwrap().placement, Placement::Split(Zone::Right));
    app.ui.docking.validate().unwrap();
    app.run(COMMAND, Value::Null).unwrap();
    assert!(!app.ui.docking.layout.contains(&Panel::Assistant), "the menu item and button hide it again");
    app.run(COMMAND, json!({})).unwrap();
    app.run(COMMAND, json!({})).unwrap();
    assert!(app.ui.docking.layout.contains(&Panel::Assistant), "JSON calls only open it");
    let limits = crate::docking::panel_limits(&Panel::Assistant);
    assert_eq!((limits.min.x, limits.max.x), (280.0, 600.0));
}

#[test]
fn pi_cores_name_for_the_agent_names_the_panel_and_stays_in_the_prefs() {
    use crate::assistant::name;
    let fake = online();
    let mut app = app_with(&fake);
    assert_eq!(name::name(&app), "Kiến trúc");
    name::refresh(&mut app);
    assert_eq!(Panel::Assistant.label(), "Kiến trúc", "the dock tab");
    let view = crate::menus::tree(&app).into_iter().find(|(menu, _)| menu == "View").map(|(_, entries)| entries).unwrap_or_default();
    assert!(view.iter().any(|entry| matches!(entry, Entry::Item { id, label, .. } if id == COMMAND && label == "Kiến trúc")), "View ▸ Kiến trúc");

    // After a restart, before pi-core answers: the name it gave last time.
    let prefs = app.prefs_json();
    let mut restarted = app_with(&Rc::new(Fake::default()));
    assert_eq!(name::name(&restarted), name::DEFAULT_NAME);
    restarted.load_prefs(&prefs);
    assert_eq!(name::name(&restarted), "Kiến trúc");

    // Renamed on pi-core: the new name shows and is kept.
    fake.agents.borrow_mut().agents[0].name = "  PI CAD Kiến trúc ".into();
    name::refresh(&mut app);
    assert_eq!(app.ui.picore_agent_name, "PI CAD Kiến trúc");
    assert_eq!(Panel::Assistant.label(), "PI CAD Kiến trúc");

    // A blank name on pi-core keeps the saved one.
    fake.agents.borrow_mut().agents[0].name = " ".into();
    name::refresh(&mut app);
    assert_eq!(name::name(&app), "PI CAD Kiến trúc");

    let mut plain = CadApp::new(Session::empty(), Services::default());
    assert_eq!(name::name(&plain), "PI CAD", "pi-core's default for UbotCAD");
    name::refresh(&mut plain);
    assert_eq!(Panel::Assistant.label(), "PI CAD");
}

#[test]
fn the_status_bar_button_shows_the_panel() {
    let fake = online();
    let mut h =
        Harness::builder().with_size(vec2(1366.0, 200.0)).build_ui_state(|ui, app: &mut CadApp| crate::chrome::status_bar(app, ui), app_with(&fake));
    h.run_steps(2);
    h.get_by_label("Kiến trúc").click();
    h.run_steps(2);
    assert!(h.state().ui.docking.layout.contains(&Panel::Assistant));
    let mut plain = Harness::builder()
        .with_size(vec2(1366.0, 200.0))
        .build_ui_state(|ui, app: &mut CadApp| crate::chrome::status_bar(app, ui), CadApp::new(Session::empty(), Services::default()));
    plain.run_steps(2);
    assert!(plain.query_by_label("PI CAD").is_none());
}

#[test]
fn unpaired_shows_connect_which_opens_the_picore_dialog() {
    let fake = Rc::new(Fake::default());
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Chưa kết nối pi-core.").is_some());
    assert!(h.query_by_role(Role::MultilineTextInput).is_none(), "nothing to type into before pairing");
    h.get_by_label("Kết nối pi-core").click();
    h.run_steps(2);
    assert_eq!(h.state().ui.dialog.as_deref(), Some(crate::picore::DIALOG));
}

#[test]
fn enter_sends_and_shift_enter_adds_a_line() {
    let fake = online();
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::MultilineTextInput).type_text("Vẽ lưới trục");
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    h.run_steps(1);
    h.get_by_role(Role::MultilineTextInput).type_text("6×4");
    h.run_steps(1);
    assert_eq!(h.state().assistant.draft, "Vẽ lưới trục\n6×4");
    assert!(fake.sent.borrow().is_empty());
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(*fake.sent.borrow(), ["Vẽ lưới trục\n6×4"]);
    assert_eq!(h.state().assistant.draft, "", "the box empties once sent");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(fake.sent.borrow().len(), 1, "an empty box sends nothing");
}

#[test]
fn stop_shows_only_while_running() {
    let fake = online();
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Dừng").is_none());
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.running = true;
        chat.streaming = Some("Đang vẽ lưới trục".into());
    }
    h.run_steps(2);
    assert!(h.query_by_label("Đang vẽ lưới trục").is_some(), "the reply streams as it arrives");
    h.get_by_label("Dừng").click();
    h.run_steps(2);
    assert_eq!(fake.stops.get(), 1);
    assert!(!disabled(&h, "Gửi") || h.state().assistant.draft.is_empty(), "a message mid-run steers it");
}

#[test]
fn approval_buttons_send_each_decision() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.running = true;
        chat.approvals = vec![Approval {
            id: "ap1".into(),
            tool: "cad_command".into(),
            details: vec![("Lệnh".into(), "LINE 0,0 10,0".into())],
            always_allowed: true,
            ..Approval::default()
        }];
    }
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Trợ lý cần bạn cho phép chạy cad_command.").is_some());
    assert!(h.query_by_label("Lệnh: LINE 0,0 10,0").is_some());
    for label in ["Cho phép", "Luôn cho phép", "Từ chối"] {
        assert!(!h.get_by_label(label).is_focused(), "{label} is not preselected");
    }
    for label in ["Cho phép", "Luôn cho phép", "Từ chối"] {
        h.get_by_label(label).click();
        h.run_steps(2);
    }
    let expected = [ApprovalDecision::Allow, ApprovalDecision::AlwaysAllow, ApprovalDecision::Deny].map(|decision| ("ap1".to_owned(), decision));
    assert_eq!(*fake.decisions.borrow(), expected);
    assert!(h.query_by_label("Đã từ chối.").is_some(), "a short confirmation follows");
}

fn one_approval(always_allowed: bool, awaiting_reviewer: bool) -> Rc<Fake> {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.running = true;
        chat.approvals = vec![Approval { id: "ap1".into(), tool: "cad_save".into(), always_allowed, awaiting_reviewer, ..Approval::default() }];
    }
    fake
}

#[test]
fn always_level_hides_always_allow() {
    let fake = one_approval(false, false);
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Luôn cho phép").is_none(), "pi-core asks about this tool every time");
    h.get_by_label("Cho phép").click();
    h.run_steps(2);
    assert_eq!(*fake.decisions.borrow(), [("ap1".to_owned(), ApprovalDecision::Allow)]);
}

#[test]
fn reviewer_bound_approval_shows_waiting() {
    let fake = one_approval(true, true);
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Trợ lý cần bạn cho phép chạy cad_save.").is_some());
    assert!(h.query_by_label("Đang chờ người duyệt").is_some());
    for label in ["Cho phép", "Luôn cho phép", "Từ chối"] {
        assert!(h.query_by_label(label).is_none(), "{label}: only another person decides");
    }
}

#[test]
fn replaced_shows_take_over() {
    let fake = online();
    fake.link.set(ChatLink::Replaced);
    let mut app = app_with(&fake);
    app.assistant.draft = "Vẽ cột".into();
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Cửa sổ UbotCAD khác đang nhận lệnh vẽ.").is_some());
    assert!(disabled(&h, "Gửi"));
    h.get_by_label("Dùng cửa sổ này").click();
    h.run_steps(2);
    assert_eq!(fake.take_overs.get(), 1);
}

#[test]
fn offline_and_connecting_keep_the_history_but_not_sending() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::User("Vẽ cột".into()), ChatMessage::Assistant("Đã vẽ.".into())];
    }
    let mut app = app_with(&fake);
    app.assistant.draft = "tiếp".into();
    fake.link.set(ChatLink::Offline);
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Mất kết nối, đang thử lại. Lịch sử vẫn xem được.").is_some());
    assert!(h.query_by_label("Đã vẽ.").is_some());
    assert!(disabled(&h, "Gửi"));
    fake.link.set(ChatLink::Connecting);
    h.run_steps(2);
    assert!(h.query_by_label("Đang kết nối…").is_some());
    assert!(disabled(&h, "Gửi"));
    fake.link.set(ChatLink::Online);
    h.run_steps(2);
    assert!(!disabled(&h, "Gửi"));
}

#[test]
fn no_cad_agent_shows_the_hint_and_disables_send() {
    let fake = online();
    *fake.agents.borrow_mut() = AgentChoice { agents: Vec::new(), selected: None, loaded: true };
    let mut app = app_with(&fake);
    app.assistant.draft = "Vẽ cột".into();
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Chưa có agent nào bật công cụ UbotCAD; nhờ quản trị bật trong Danh mục Agent.").is_some());
    assert!(disabled(&h, "Gửi"));
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(fake.sent.borrow().is_empty());
    assert_eq!(h.state().assistant.draft, "Vẽ cột", "what was typed stays");
}

#[test]
fn one_agent_shows_no_picker_and_two_do() {
    let fake = online();
    let mut app = app_with(&fake);
    app.assistant.draft = "Vẽ cột".into();
    let h = harness(app, 400.0);
    assert!(h.query_by_role(Role::ComboBox).is_none(), "pi-core named the one agent");
    assert!(!disabled(&h, "Gửi"), "the single agent is used");
    drop(h);
    fake.agents.borrow_mut().agents.push(Agent { id: "a2".into(), name: "Kết cấu".into() });
    let h = harness(app_with(&fake), 400.0);
    assert_eq!(h.query_all_by_role(Role::ComboBox).count(), 1, "the agent picker");
}

#[test]
fn no_projects_hide_the_project_picker_and_save_version() {
    let fake = online();
    *fake.projects.borrow_mut() = ProjectChoice { loaded: true, ..ProjectChoice::default() };
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Dự án").is_none());
    assert!(h.query_by_label("Lưu phiên bản").is_none());
    drop(h);
    let project = Project { id: "p1".into(), name: "Nhà A".into(), owner: true, roles: Vec::new() };
    *fake.projects.borrow_mut() =
        ProjectChoice { projects: vec![project], selected: None, loaded: true, available: true, locked: true, ubotbuild: false };
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Dự án").is_some(), "an older server's projects keep the picker");
    assert!(h.query_by_label("Lưu phiên bản").is_none(), "the open chat is in no project");
    drop(h);
    fake.projects.borrow_mut().selected = Some("p1".into());
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Lưu phiên bản").is_some());
}

#[test]
fn web_only_item_links_to_the_web() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.id = Some("c-42".into());
        chat.messages = vec![ChatMessage::Unsupported];
    }
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Nội dung này chỉ xem được trên web.").is_some());
    h.get_by_label("Mở trên web").click();
    h.step();
    let urls: Vec<String> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(urls, ["https://pi-core.example/chat/c-42"]);
}

#[test]
fn chat_list_opens_a_chat_and_new_chat_starts_one() {
    let fake = online();
    *fake.chats.borrow_mut() = vec![
        ChatSummary {
            id: "c1".into(),
            title: "Lưới trục".into(),
            updated: "2026-11-12T09:30:00Z".into(),
            this_drawing: false,
            ..ChatSummary::default()
        },
        ChatSummary { id: "c0".into(), title: String::new(), updated: "2026-11-11T08:00:00Z".into(), this_drawing: false, ..ChatSummary::default() },
    ];
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Lưới trục").is_some(), "the open chat's title");
    h.get_by_label("Lịch sử chat").click();
    h.run_steps(2);
    h.get_by_label("Chat chưa đặt tên").click();
    h.run_steps(2);
    h.get_by_label("Chat mới").click();
    h.run_steps(2);
    assert_eq!(*fake.opened.borrow(), [Some("c0".to_owned()), None]);
    assert!(!h.state().assistant.show_chats);
}

#[test]
fn opening_the_chat_history_reloads_it_each_time() {
    let fake = online();
    let mut h = harness(app_with(&fake), 400.0);
    for (click, reloads) in [(1, 1), (2, 1), (3, 2)] {
        h.get_by_label("Lịch sử chat").click();
        h.run_steps(2);
        assert_eq!(fake.reloads.get(), reloads, "after click {click}: only opening reloads");
    }
}

#[test]
fn tool_steps_are_one_line_and_expand_to_the_result() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::Tool {
            name: "cad_command".into(),
            drawing_title: Some("Mặt bằng tầng 1.dwg".into()),
            ok: Some(true),
            detail: "Đã vẽ 1 đường.".into(),
        }];
    }
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Đã vẽ 1 đường.").is_none());
    h.get_by_label("cad_command · Mặt bằng tầng 1.dwg").click();
    h.run_steps(2);
    assert!(h.query_by_label("Đã vẽ 1 đường.").is_some());
}

#[test]
fn render_images_show_inline_and_other_files_save() {
    let fake = online();
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(800, 400, image::Rgba([10, 20, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    fake.files.borrow_mut().insert("img".into(), FileFetch::Ready(png.into(), "image/png".into()));
    fake.files.borrow_mut().insert("dwg".into(), FileFetch::Ready(b"AC1032".as_slice().into(), "application/acad".into()));
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![
            ChatMessage::File { id: "img".into(), name: "render.png".into(), mime: "image/png".into(), size: 1000 },
            ChatMessage::File { id: "dwg".into(), name: "../Mặt bằng.dwg".into(), mime: "application/acad".into(), size: 2048 },
        ];
    }
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = asked.clone();
    let mut app = app_with(&fake);
    app.services.pick_save = Some(Box::new(move |name: &str| {
        log.borrow_mut().push(name.to_owned());
        None
    }));
    let mut h = harness(app, 300.0);
    let image = h.get_by_role(Role::Image).rect();
    assert!(image.width() <= 300.0 && (image.width() / image.height() - 2.0).abs() < 0.05, "{image:?}");
    h.get_by_label("Tải về…").click();
    h.run_steps(2);
    assert_eq!(*asked.borrow(), ["Mặt bằng.dwg"], "the dialog suggests the name, never a path");
}

fn result_cards(fake: &Rc<Fake>, files: &[(&str, &str, FileFetch)]) -> Harness<'static, CadApp> {
    for (id, _, fetch) in files {
        fake.files.borrow_mut().insert((*id).into(), fetch.clone());
    }
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = files
            .iter()
            .map(|(id, name, _)| ChatMessage::File { id: (*id).into(), name: (*name).into(), mime: "application/octet-stream".into(), size: 2048 })
            .collect();
    }
    harness(app_with(fake), 400.0)
}

#[test]
fn result_cards_offer_open_now_only_for_safe_kinds() {
    let fake = online();
    let ready = || FileFetch::Ready(b"x".as_slice().into(), "application/octet-stream".into());
    let h = result_cards(
        &fake,
        &[("dwg", "Mặt bằng.dwg", ready()), ("pdf", "bao-cao.pdf", ready()), ("exe", "cai.exe", ready()), ("m", "a.xlsm", ready())],
    );
    assert_eq!(h.query_all_by_label("Mở ngay").count(), 2, "a drawing and a PDF, never a program or a macro book");
    assert_eq!(h.query_all_by_label("Tải về…").count(), 4);
    assert!(fake.copies.borrow().is_empty(), "nothing is fetched or written before a press");
}

#[test]
fn open_now_asks_for_the_checked_copy_and_says_why_it_failed() {
    let fake = online();
    let mut h = result_cards(&fake, &[("pdf", "../bao-cao.pdf", FileFetch::Ready(b"%PDF".as_slice().into(), "application/pdf".into()))]);
    h.get_by_label("Mở ngay").click();
    h.run_steps(2);
    assert_eq!(*fake.copies.borrow(), [("pdf".to_owned(), "../bao-cao.pdf".to_owned())]);
    assert_eq!(h.state().assistant.notice.as_ref().map(|(text, _)| text.as_str()), Some("Không mở được: không có thư mục tạm"));
}

#[test]
fn a_file_that_failed_its_check_offers_retry() {
    let fake = online();
    let corrupt = crate::assistant::corrupt_file_text();
    let mut h = result_cards(&fake, &[("bad", "bao-cao.pdf", FileFetch::Failed(corrupt.clone()))]);
    assert!(h.query_by_label("Thử lại").is_none(), "nothing shown before a press");
    h.get_by_label("Tải về…").click();
    h.run_steps(2);
    // On the card, and as the notice of the press.
    assert_eq!(h.query_all_by_label(&format!("Không tải được bao-cao.pdf: {corrupt}")).count(), 2);
    h.get_by_label("Thử lại").click();
    h.run_steps(2);
    assert_eq!(*fake.retried.borrow(), ["bad"]);
}

#[test]
fn a_large_download_shows_its_progress_and_waits() {
    let fake = online();
    let mut h = result_cards(&fake, &[("big", "mo-hinh.dwg", FileFetch::Downloading { done: 10 << 20, total: 80 << 20 })]);
    h.get_by_label("Tải về…").click();
    h.run_steps(2);
    assert!(h.query_by_label("10.0 MB / 80.0 MB").is_some());
    assert!(disabled(&h, "Tải về…") && disabled(&h, "Mở ngay"), "both wait for the file");
    assert!(fake.copies.borrow().is_empty());
}

#[test]
fn narrow_panel_has_no_horizontal_scroll() {
    let fake = online();
    let reply = "## Kết quả kiểm tra\n\n\
        Đường dẫn: https://pi-core.example/a/very/long/address/that/does/not/break/anywhere/at/all/0123456789\n\n\
        - **Trục A**: nhịp 6 m\n- *Trục B*: `LINE 0,0 6000,0`\n\n\
        ```\n(command \"_.LINE\" '(0 0) '(60000 0) \"\") ; a very long line of LISP that must wrap\n```\n\n\
        | Trục | Nhịp | Cột | Ghi chú |\n|---|---|---|---|\n| A | 6000 | C1 | ổn định |\n\n\
        | a | b | c | d | e | f |\n|---|---|---|---|---|---|\n| 1 | 2 | 3 | 4 | 5 | 6 |\n";
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![
            ChatMessage::User("Kiểm tra lưới trục của bản vẽ Mặt bằng tầng 1 và báo nhịp".into()),
            ChatMessage::Tool {
                name: "cad_query".into(),
                drawing_title: Some("Mặt bằng tầng 1 – phương án điều chỉnh lần thứ ba.dwg".into()),
                ok: None,
                detail: String::new(),
            },
            ChatMessage::Assistant(reply.into()),
            ChatMessage::File { id: "f".into(), name: "Bao-cao-kiem-tra-luoi-truc-tang-1-phuong-an-3.xlsx".into(), mime: "x".into(), size: 12_345 },
            ChatMessage::Unsupported,
        ];
        chat.approvals =
            vec![Approval { id: "ap".into(), tool: "cad_execute".into(), args: "x".repeat(400), always_allowed: true, ..Approval::default() }];
        chat.running = true;
    }
    fake.agents.borrow_mut().agents.push(Agent { id: "a2".into(), name: "Kết cấu và hạ tầng kỹ thuật khu đô thị".into() });
    let h = harness(app_with(&fake), 280.0);
    let wide: Vec<String> = h
        .query_all_by(|_| true)
        // The tree's root has no rect of its own.
        .filter(|node| node.accesskit_node().bounding_box().is_some())
        .filter(|node| node.rect().right() > 280.5 || node.rect().left() < -0.5)
        .map(|node| format!("{:?} {:?} {:?}", node.accesskit_node().role(), node.accesskit_node().label(), node.rect()))
        .collect();
    assert!(wide.is_empty(), "wider than the panel:\n{}", wide.join("\n"));
}

/// The agent's circle on the drawing in view, in a turn that ended with `status`.
fn ai_circle_turn(app: &mut CadApp, status: crate::AiTurnStatus) -> u64 {
    let uid = app.session.state().unwrap().uid;
    let before = app.session.state().unwrap().doc.clone();
    app.ai_turn_mut(uid, "s1");
    app.session.execute("circle", &json!({"center": [110.0, 100.0], "radius": 10.0})).unwrap();
    let after = app.session.state().unwrap().doc.clone();
    let turn = app.ai_turn_mut(uid, "s1");
    turn.ledger.record(&before, &after);
    turn.status = status;
    uid
}

/// Two drawings; `Drawing1` is in view and the agent's circle is on `Drawing2`.
fn app_with_agent_drawing() -> (Rc<Fake>, CadApp, u64) {
    let fake = online();
    let mut app = app_with(&fake);
    app.session.new_drawing(true);
    app.session.new_drawing(true);
    let uid = ai_circle_turn(&mut app, crate::AiTurnStatus::Completed);
    app.session.active = 0;
    (fake, app, uid)
}

fn active_title(app: &CadApp) -> String {
    app.session.state().unwrap().title.clone()
}

fn kinds_in(app: &CadApp, index: usize) -> (usize, usize) {
    let model = &app.session.docs[index].doc.model;
    let circles = model.iter().filter(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Circle(_))).count();
    let lines = model.iter().filter(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Line(_))).count();
    (circles, lines)
}

#[test]
fn card_shows_the_tab_and_xem_switches_to_it() {
    let (_fake, app, _) = app_with_agent_drawing();
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("AI đã vẽ ở Drawing2").is_some());
    assert_eq!(active_title(h.state()), "Drawing1", "the card alone never switches");
    h.get_by_label("Xem").click();
    h.run_steps(3);
    assert_eq!(active_title(h.state()), "Drawing2");
    let view = h.state().session.state().unwrap().view();
    assert!((view.center.x - 110.0).abs() < 1e-6 && (view.center.y - 100.0).abs() < 1e-6, "zoomed to the circle: {:?}", view.center);
}

#[test]
fn an_open_turn_has_no_keep_button() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.ai_turns[0].status = crate::AiTurnStatus::Open;
    let h = harness(app, 400.0);
    assert!(h.query_by_label("AI đang vẽ ở Drawing2…").is_some());
    assert!(h.query_by_label("Xem").is_some());
    assert!(h.query_by_label("Giữ").is_none());
    assert!(h.query_by_label("Bỏ").is_none());
}

#[test]
fn a_completed_turn_shows_keep_and_discard() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    ai_circle_turn(&mut app, crate::AiTurnStatus::Completed);
    let h = harness(app, 400.0);
    assert!(h.query_by_label("AI đã vẽ ở Drawing1").is_some());
    assert!(h.query_by_label("Thêm 1 · Sửa 0 · Xoá 0").is_some());
    for label in ["Xem", "Giữ", "Bỏ", "Tô sáng"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Bấm Bỏ để hoàn tác cả lượt, hoặc Ctrl+Z.").is_none(), "a completed turn needs no hint");
}

#[test]
fn an_aborted_turn_says_it_stopped() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.ai_turns[0].status = crate::AiTurnStatus::Aborted;
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Đã dừng. AI đã vẽ ở Drawing2 trước khi dừng.").is_some());
    assert!(h.query_by_label("Bấm Bỏ để hoàn tác cả lượt, hoặc Ctrl+Z.").is_some());
    assert!(h.query_by_label("Giữ").is_some() && h.query_by_label("Bỏ").is_some());
    h.state_mut().ai_turns[0].status = crate::AiTurnStatus::Error;
    h.run_steps(2);
    assert!(h.query_by_label("Lượt AI gặp lỗi. AI đã vẽ ở Drawing2.").is_some());
}

#[test]
fn keep_closes_the_card() {
    let (_fake, app, _) = app_with_agent_drawing();
    let mut h = harness(app, 400.0);
    h.get_by_label("Giữ").click();
    h.run_steps(2);
    assert!(h.state().ai_turns.is_empty());
    assert!(h.query_by_label("AI đã vẽ ở Drawing2").is_none());
    assert_eq!(kinds_in(h.state(), 1), (1, 0), "keeping leaves the drawing alone");
    assert!(h.state().ai_discards.is_empty(), "nothing is sent to pi-core");
}

#[test]
fn discard_removes_the_circles_and_keeps_the_users_line() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.session.active = 1;
    app.session.execute("line", &json!({"points": [[0.0, 0.0], [50.0, 0.0]]})).unwrap();
    app.session.active = 0;
    let mut h = harness(app, 400.0);
    h.get_by_label("Bỏ").click();
    h.run_steps(3);
    assert_eq!(active_title(h.state()), "Drawing2", "Bỏ goes to the turn's tab");
    assert_eq!(kinds_in(h.state(), 1), (0, 1));
    assert!(h.state().ai_turns.is_empty());
    assert!(h.query_by_label("Đã bỏ 1 thay đổi của AI.").is_some());
}

#[test]
fn discard_with_conflicts_asks_first() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.session.active = 1;
    let circle = app.session.doc().unwrap().model.iter().next().unwrap().handle;
    app.session.execute("erase", &json!({"handles": [circle.hex()]})).unwrap();
    app.session.execute("circle", &json!({"center": [0.0, 0.0], "radius": 5.0})).unwrap();
    app.session.active = 0;
    let mut h = harness(app, 400.0);
    h.get_by_label("Bỏ").click();
    h.run_steps(2);
    assert!(h.query_by_label("1 đối tượng của lượt này đã bị sửa sau đó. Bỏ sẽ hoàn lại cả các sửa đó.").is_some());
    h.get_by_label("Huỷ").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("đã bị sửa sau đó").is_none());
    assert_eq!(h.state().ai_turns.len(), 1);
    assert_eq!(kinds_in(h.state(), 1), (1, 0), "Huỷ changes nothing");
    h.get_by_label("Bỏ").click();
    h.run_steps(2);
    h.get_by_label("Vẫn bỏ").click();
    h.run_steps(3);
    assert!(h.state().ai_turns.is_empty());
    assert_eq!(kinds_in(h.state(), 1), (1, 0), "the user's own circle stays");
}

#[test]
fn discard_during_a_command_says_why() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.start("line");
    assert!(app.session.running.is_some());
    let mut h = harness(app, 400.0);
    h.get_by_label("Bỏ").click();
    h.run_steps(2);
    assert!(h.query_by_label("Kết thúc lệnh đang chạy rồi bấm Bỏ.").is_some());
    assert_eq!(h.state().ai_turns.len(), 1);
    assert_eq!(active_title(h.state()), "Drawing1");
    h.state_mut().session.cancel();
    h.state_mut().session.docs[1].ai_group = Some("s2".into());
    h.get_by_label("Bỏ").click();
    h.run_steps(2);
    assert!(h.query_by_label("AI khác đang vẽ trên bản vẽ này; đợi xong rồi bấm Bỏ.").is_some());
    assert_eq!(h.state().ai_turns.len(), 1);
}

#[test]
fn status_bar_chip_when_the_panel_is_hidden() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.ai_turns[0].status = crate::AiTurnStatus::Open;
    let chip = "AI: chờ Giữ/Bỏ";
    let mut h = Harness::builder().with_size(vec2(1366.0, 200.0)).build_ui_state(|ui, app: &mut CadApp| crate::chrome::status_bar(app, ui), app);
    h.run_steps(3);
    assert!(h.query_by_label(chip).is_none(), "an open turn waits for nothing yet");
    h.state_mut().ai_turns[0].status = crate::AiTurnStatus::Completed;
    h.run_steps(3);
    h.get_by_label(chip).click();
    h.run_steps(3);
    assert!(h.state().ui.docking.layout.contains(&Panel::Assistant));
    assert!(h.query_by_label(chip).is_none(), "the panel shows the card itself");
}

#[test]
fn xem_on_a_sheet_switches_tab_but_keeps_the_sheet_view() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.session.active = 1;
    app.session.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
    let sheet = app.session.state().unwrap().view();
    app.session.active = 0;
    let mut h = harness(app, 400.0);
    h.get_by_label("Xem").click();
    h.run_steps(3);
    assert_eq!(active_title(h.state()), "Drawing2");
    assert_eq!(h.state().session.state().unwrap().view(), sheet, "the line is in model space, not on the sheet in view");
}

#[test]
fn no_card_without_a_turn() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.ai_turns.clear();
    let h = harness(app, 400.0);
    assert!(h.query_by_label_contains("AI đã vẽ ở").is_none());
    assert!(h.query_by_label("Xem").is_none());
}

#[test]
fn status_bar_names_the_ai_tab_while_the_user_views_another() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.session.docs[1].ai_group = Some("s1".into());
    let mut h = Harness::builder().with_size(vec2(1366.0, 200.0)).build_ui_state(|ui, app: &mut CadApp| crate::chrome::status_bar(app, ui), app);
    h.run_steps(3);
    assert!(h.query_by_label("AI đang vẽ ở Drawing2").is_some());
    assert_eq!(active_title(h.state()), "Drawing1", "the app never switches tab by itself");
    h.state_mut().session.docs[1].ai_group = None;
    h.run_steps(3);
    assert!(h.query_by_label("AI đang vẽ ở Drawing2").is_none());
}

fn two_marks() -> Vec<crate::AiMark> {
    use cadcraft_engine::geom::Vec2;
    vec![
        crate::AiMark { label: "Chỗ hở tường trục B".into(), shape: crate::AiMarkShape::At(Vec2::new(500.0, 300.0)) },
        crate::AiMark { label: "Cửa D3 chạm tủ".into(), shape: crate::AiMarkShape::Window(Vec2::new(0.0, 0.0), Vec2::new(100.0, 50.0)) },
    ]
}

fn view_center(app: &CadApp) -> (f64, f64) {
    let view = app.session.state().unwrap().view();
    (view.center.x, view.center.y)
}

#[test]
fn marks_rows_zoom_to_the_mark() {
    let (_fake, mut app, _) = app_with_agent_drawing();
    app.ai_turns[0].marks = two_marks();
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("AI đã vẽ ở Drawing2").is_some(), "a turn that drew keeps its title");
    assert!(h.query_by_label("Đánh dấu của AI").is_some());
    h.get_by_label("2. Cửa D3 chạm tủ").click();
    h.run_steps(3);
    assert_eq!(active_title(h.state()), "Drawing2", "a mark row goes to the turn's tab");
    let (x, y) = view_center(h.state());
    assert!((x - 50.0).abs() < 1e-6 && (y - 25.0).abs() < 1e-6, "zoomed to the window: {x},{y}");
    h.get_by_label("1. Chỗ hở tường trục B").click();
    h.run_steps(3);
    let (x, y) = view_center(h.state());
    assert!((x - 500.0).abs() < 1e-6 && (y - 300.0).abs() < 1e-6, "centred on the pin: {x},{y}");
    h.get_by_label("Giữ").click();
    h.run_steps(2);
    assert!(h.state().ai_turns.is_empty(), "keep clears the marks with the turn");
}

#[test]
fn a_marks_only_turn_has_no_discard() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    let uid = app.session.state().unwrap().uid;
    app.ai_turn_mut(uid, "s1").marks = two_marks();
    let mut h = harness(app, 400.0);
    // Marking draws nothing, so even while the turn runs the card does not say the AI is drawing.
    assert!(h.query_by_label("AI đánh dấu ở Drawing1").is_some());
    h.state_mut().ai_turns[0].status = crate::AiTurnStatus::Completed;
    h.run_steps(2);
    assert!(h.query_by_label("AI đánh dấu ở Drawing1").is_some());
    assert!(h.query_by_label("Đánh dấu của AI").is_some());
    assert!(h.query_by_label("1. Chỗ hở tường trục B").is_some());
    for absent in ["Giữ", "Bỏ", "Tô sáng"] {
        assert!(h.query_by_label(absent).is_none(), "{absent}");
    }
    assert!(h.query_by_label("Thêm 0 · Sửa 0 · Xoá 0").is_none());
    h.get_by_label("Xem").click();
    h.run_steps(3);
    let (x, y) = view_center(h.state());
    assert!((x - 250.0).abs() < 1e-6 && (y - 150.0).abs() < 1e-6, "Xem zooms to all the marks: {x},{y}");
    h.get_by_label("Ẩn").click();
    h.run_steps(2);
    assert!(h.state().ai_turns.is_empty());
    assert!(h.state().ai_discards.is_empty(), "hiding tells pi-core nothing");
}

/// Online, with a metric drawing in view.
pub(crate) fn app_with_drawing(fake: &Rc<Fake>) -> CadApp {
    let mut app = app_with(fake);
    app.session.new_drawing(true);
    app
}

fn point_picks(h: &mut Harness<'_, CadApp>, points: &[(f64, f64)]) {
    h.get_by_label("Chỉ điểm").click();
    h.run_steps(2);
    for &(x, y) in points {
        h.state_mut().session.input(cadcraft_engine::Input::Point(cadcraft_engine::geom::Vec2::new(x, y))).unwrap();
        h.run_steps(2);
    }
}

#[test]
fn pick_point_button_starts_aipick() {
    let fake = online();
    let mut h = harness(app_with_drawing(&fake), 400.0);
    h.get_by_label("Chỉ điểm").click();
    h.run_steps(2);
    let session = &h.state().session;
    assert_eq!(session.running.as_ref().map(|r| r.id.as_str()), Some("aipick"));
    assert_eq!(session.current_prompt().unwrap().display(), "Chọn điểm cho AI <Enter để xong>:");
    h.get_by_label("Chỉ vùng").click();
    h.run_steps(2);
    assert_eq!(h.state().session.current_prompt().unwrap().display(), "Chọn vùng cho AI <Enter để xong>:");
    h.state_mut().session.cancel();
    h.state_mut().session.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
    h.run_steps(2);
    assert!(disabled(&h, "Chỉ điểm") && disabled(&h, "Chỉ vùng"), "picking works in model space only");
}

#[test]
fn picks_become_chips() {
    let fake = online();
    let mut h = harness(app_with_drawing(&fake), 400.0);
    point_picks(&mut h, &[(10.0, 20.0), (30.0, 40.0)]);
    assert!(h.query_by_label("Điểm 1").is_some());
    assert!(h.query_by_label("Điểm 2").is_some());
    assert!(h.state().session.ai_picks().is_empty(), "the panel took the picks");
    let uid = h.state().session.state().unwrap().uid;
    assert_eq!(h.state().assistant.pointing.tab(), Some(uid));
}

#[test]
fn chip_close_removes_it() {
    let fake = online();
    let mut h = harness(app_with_drawing(&fake), 400.0);
    point_picks(&mut h, &[(10.0, 20.0), (30.0, 40.0)]);
    h.state_mut().session.cancel();
    h.run_steps(2);
    h.query_all_by_label("×").next().unwrap().click();
    h.run_steps(2);
    assert!(h.query_by_label("Điểm 2").is_none());
    assert!(h.query_by_label("Điểm 1").is_some(), "the other chip is numbered again");
    let left = &h.state().assistant.pointing.items;
    assert_eq!(*left, [cadcraft_engine::AiPick::Point(cadcraft_engine::geom::Vec2::new(30.0, 40.0))]);
}

#[test]
fn selection_shows_a_chip() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    for x in [0.0, 20.0, 40.0] {
        app.session.execute("circle", &json!({"center": [x, 0.0], "radius": 5.0})).unwrap();
    }
    let all: Vec<_> = app.session.doc().unwrap().model.iter().map(|e| e.handle).collect();
    app.session.set_selection(all.clone());
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Đã chọn 3 đối tượng").is_some());
    h.query_all_by_label("×").next().unwrap().click();
    h.run_steps(2);
    assert!(h.query_by_label("Đã chọn 3 đối tượng").is_none(), "× hides it");
    h.state_mut().session.set_selection(all[..2].to_vec());
    h.run_steps(2);
    assert!(h.query_by_label("Đã chọn 2 đối tượng").is_some(), "a new selection brings it back");
    h.state_mut().session.set_selection(Vec::new());
    h.run_steps(2);
    assert!(h.query_by_label_contains("Đã chọn").is_none());
}

#[test]
fn tab_switch_clears_point_chips() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    app.session.new_drawing(true);
    let mut h = harness(app, 400.0);
    point_picks(&mut h, &[(10.0, 20.0)]);
    assert!(h.query_by_label("Điểm 1").is_some());
    h.state_mut().run("document.switch", json!({"index": 0})).unwrap();
    h.run_steps(2);
    assert!(h.query_by_label("Điểm 1").is_none());
    assert!(h.state().assistant.pointing.items.is_empty());
    assert!(h.query_by_label("Đã bỏ các chỉ trỏ của bản vẽ trước").is_some());
}

#[test]
fn sending_clears_point_chips_and_keeps_the_selection_chip() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    for x in [0.0, 20.0, 40.0] {
        app.session.execute("circle", &json!({"center": [x, 0.0], "radius": 5.0})).unwrap();
    }
    let all: Vec<_> = app.session.doc().unwrap().model.iter().map(|e| e.handle).collect();
    app.session.set_selection(all);
    let mut h = harness(app, 400.0);
    point_picks(&mut h, &[(10.0, 20.0)]);
    h.state_mut().session.cancel();
    h.run_steps(2);
    assert!(h.query_by_label("Điểm 1").is_some());
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::MultilineTextInput).type_text("Sửa chỗ này");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(*fake.sent.borrow(), ["Sửa chỗ này"]);
    let pointing = fake.pointings.borrow()[0].clone().expect("a drawing is open, so the message points");
    let kinds: Vec<&str> = pointing["items"].as_array().unwrap().iter().filter_map(|item| item["kind"].as_str()).collect();
    assert_eq!(kinds, ["point", "selection"]);
    assert_eq!(pointing["items"][0]["at"], json!([10, 20]));
    assert_eq!(pointing["items"][1]["count"], 3);
    assert!(h.query_by_label("Điểm 1").is_none(), "the point chip went with the message");
    assert!(h.state().assistant.pointing.items.is_empty());
    assert!(h.query_by_label("Đã chọn 3 đối tượng").is_some(), "the selection chip follows the selection");
}

#[test]
fn without_a_drawing_nothing_is_pointed() {
    let fake = online();
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::MultilineTextInput).type_text("Chào");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(*fake.pointings.borrow(), [None]);
}

#[test]
fn a_pointed_line_shows_in_the_conversation() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::Pointed { summary: "Đã chỉ: 1 điểm".into() }, ChatMessage::User("Sửa chỗ này".into())];
    }
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Đã chỉ: 1 điểm").is_some());
    assert!(h.query_by_label("Sửa chỗ này").is_some());
}

#[test]
fn ask_ai_adds_a_point_chip_and_focuses_the_input() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    assert!(!crate::docking::showing(&app.ui.docking.layout, Panel::Assistant));
    app.canvas.menu_point = Some(cadcraft_engine::geom::Vec2::new(10.0, 20.0));
    crate::context_menu::choose(&mut app, crate::context_menu::ASK_AI);
    assert!(crate::docking::showing(&app.ui.docking.layout, Panel::Assistant), "a hidden panel opens");
    let h = harness(app, 400.0);
    assert!(h.query_by_label("Điểm 1").is_some());
    assert_eq!(h.state().assistant.pointing.items, [AiPick::Point(cadcraft_engine::geom::Vec2::new(10.0, 20.0))]);
    let uid = h.state().session.state().unwrap().uid;
    assert_eq!(h.state().assistant.pointing.tab(), Some(uid));
    assert!(h.get_by_role(Role::MultilineTextInput).is_focused());
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

fn upload_status(fake: &Fake, key: u64, status: UploadStatus) {
    fake.upload_states.borrow_mut().insert(key, Upload { name: String::new(), mime: String::new(), size: 0, sent: 0, status });
}

/// Adds `plan.pdf` (8 bytes) to the next message; returns its upload key.
fn attach_pdf(app: &mut CadApp) -> u64 {
    let host = app.services.assistant.clone().unwrap();
    add_draft(&mut app.assistant, host.as_ref(), "plan.pdf", b"%PDF-1.7".as_slice().into());
    app.assistant.drafts.last().unwrap().key
}

fn scratch_dir(test: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadcraft-assistant-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn attach_button_uploads_each_picked_file() {
    let fake = online();
    let dir = scratch_dir("attach");
    let path = dir.join("x.png");
    let bytes = png(4, 3);
    std::fs::write(&path, &bytes).unwrap();
    let picked = path.to_string_lossy().into_owned();
    let kinds = Rc::new(RefCell::new(Vec::new()));
    let log = kinds.clone();
    let mut app = app_with(&fake);
    app.services.pick_open_many = Some(Box::new(move |kind: &crate::FileKind| {
        log.borrow_mut().push(kind.extensions.to_vec());
        vec![picked.clone()]
    }));
    let mut h = harness(app, 400.0);
    h.get_by_label("Đính kèm…").click();
    h.run_steps(2);
    std::fs::remove_dir_all(&dir).unwrap();
    let uploads = fake.uploads.borrow();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].0, "x.png");
    assert_eq!(&*uploads[0].1, bytes.as_slice());
    assert_eq!(kinds.borrow()[0], ATTACH_KIND.extensions);
    assert_eq!(h.state().assistant.drafts.len(), 1);
}

#[test]
fn a_chip_shows_its_status_and_x_removes_it() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    upload_status(&fake, key, UploadStatus::Processing);
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("plan.pdf · 8 B").is_some());
    assert!(h.query_by_label("Đang xử lý…").is_some());
    h.get_by_label("×").click();
    h.run_steps(2);
    assert_eq!(*fake.forgotten.borrow(), [key]);
    assert!(h.state().assistant.drafts.is_empty());
    assert!(h.query_by_label("plan.pdf · 8 B").is_none());
    assert!(h.query_by_label("Đang xử lý…").is_none());
}

#[test]
fn a_failed_upload_shows_why() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    upload_status(&fake, key, UploadStatus::Failed("Tệp lớn hơn 50 MB.".into()));
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Lỗi: Tệp lớn hơn 50 MB. · Không gửi kèm tệp này").is_some());
    assert!(disabled(&h, "Gửi"), "nothing to send yet");
    // PIH V06 G15: the failed file is left out; the rest of the message goes.
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::MultilineTextInput).type_text("vẽ");
    h.run_steps(1);
    assert!(!disabled(&h, "Gửi"), "a failed file does not hold the message");
    h.get_by_label("Gửi").click();
    h.run_steps(2);
    assert_eq!(*fake.sent.borrow(), ["vẽ"]);
    assert_eq!(*fake.sent_files.borrow(), [Vec::<String>::new()]);
    assert!(h.state().assistant.drafts.is_empty(), "the failed chip goes with the message");
}

#[test]
fn a_ready_file_goes_without_the_failed_one() {
    let fake = online();
    let mut app = app_with(&fake);
    let failed = attach_pdf(&mut app);
    let ready = attach_pdf(&mut app);
    upload_status(&fake, failed, UploadStatus::Failed("Tệp lớn hơn 50 MB.".into()));
    upload_status(&fake, ready, UploadStatus::Ready("f2".into()));
    let mut h = harness(app, 400.0);
    assert!(!disabled(&h, "Gửi"));
    let send = h.get_by_label("Gửi").rect();
    for button in h.get_all_by_label("Nhập nét PDF") {
        assert!(button.rect().right() <= 400.0, "each chip keeps its buttons in the panel: {:?}", button.rect());
    }
    assert!(send.right() <= 400.0, "a long failure line never pushes Gửi out of the panel: {send:?}");
    h.get_by_label("Gửi").click();
    h.run_steps(2);
    assert_eq!(*fake.sent_files.borrow(), [vec!["f2".to_owned()]]);
}

#[test]
fn office_and_archive_files_can_be_picked() {
    for extension in ["doc", "xls", "ppt", "pptx", "zip", "rar", "7z"] {
        assert!(ATTACH_KIND.extensions.contains(&extension), "{extension}");
    }
}

#[test]
fn many_files_scroll_in_a_short_list() {
    let fake = online();
    let mut app = app_with(&fake);
    for _ in 0..10 {
        let key = attach_pdf(&mut app);
        upload_status(&fake, key, UploadStatus::Ready(format!("f{key}")));
    }
    let h = harness(app, 260.0);
    let input = h.get_by_role(Role::MultilineTextInput).rect();
    assert!(input.bottom() <= 640.0, "the message box stays on screen: {input:?}");
    // Off-screen chips keep their places in the tree, so the list is measured by where the input starts.
    let first = h.get_all_by_label("plan.pdf · 8 B").map(|chip| chip.rect().top()).fold(f32::MAX, f32::min);
    assert!(input.top() - first <= crate::assistant::attachments::CHIPS_MAX_HEIGHT + 60.0, "{first}..{}", input.top());
}

#[test]
fn send_waits_for_uploads() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    upload_status(&fake, key, UploadStatus::Uploading);
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Đang tải lên…").is_some());
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.get_by_role(Role::MultilineTextInput).type_text("vẽ");
    h.run_steps(1);
    assert!(disabled(&h, "Gửi"));
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(fake.sent.borrow().is_empty(), "Enter waits too");
    upload_status(&fake, key, UploadStatus::Ready("f1".into()));
    h.run_steps(2);
    assert!(!disabled(&h, "Gửi"));
    h.get_by_label("Gửi").click();
    h.run_steps(2);
    assert_eq!(*fake.sent.borrow(), ["vẽ"]);
    assert_eq!(*fake.sent_files.borrow(), [vec!["f1".to_owned()]]);
    assert!(h.state().assistant.drafts.is_empty());
    assert!(h.query_by_label("plan.pdf · 8 B").is_none());
    assert_eq!(*fake.forgotten.borrow(), [key], "the host forgets what was sent");
}

#[test]
fn a_file_alone_can_be_sent() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    upload_status(&fake, key, UploadStatus::Ready("f1".into()));
    let mut h = harness(app, 400.0);
    assert!(!disabled(&h, "Gửi"));
    h.get_by_label("Gửi").click();
    h.run_steps(2);
    assert_eq!(*fake.sent.borrow(), [""]);
    assert_eq!(*fake.sent_files.borrow(), [vec!["f1".to_owned()]]);
}

#[test]
fn paste_image_adds_a_chip() {
    let fake = online();
    let mut app = app_with(&fake);
    paste_image(&mut app, png(200, 100));
    assert_eq!(fake.uploads.borrow()[0].0, "clipboard.png");
    let h = harness(app, 400.0);
    let thumbnail = h.get_by_role(Role::Image).rect();
    assert!((thumbnail.height() - 48.0).abs() < 0.5 && (thumbnail.width() - 96.0).abs() < 0.5, "{thumbnail:?}");
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// One frame with `path` dropped and the pointer at `at`; returns the drops left for the app.
fn drop_frame(app: &mut CadApp, path: &std::path::Path, at: egui::Pos2) -> usize {
    let ctx = egui::Context::default();
    let mut raw = egui::RawInput::default();
    raw.events.push(egui::Event::PointerMoved(at));
    raw.dropped_files.push(Arc::new(Dropped(path.to_owned())));
    let mut left = usize::MAX;
    let mut output = ctx.run_ui(raw, |ui| {
        take_drops(app, ui.ctx());
        left = ui.input(|i| i.raw.dropped_files.len());
    });
    output.textures_delta.clear();
    left
}

#[test]
fn files_dropped_on_the_panel_become_chips() {
    let fake = online();
    let dir = scratch_dir("drop");
    let path = dir.join("mặt bằng.pdf");
    std::fs::write(&path, b"%PDF-1.7").unwrap();
    let mut app = app_with(&fake);
    app.run(COMMAND, json!({})).unwrap();
    app.assistant.rect = Some(egui::Rect::from_min_size(egui::pos2(900.0, 0.0), vec2(400.0, 700.0)));
    let outside = drop_frame(&mut app, &path, egui::pos2(300.0, 300.0));
    assert_eq!(outside, 1, "a drop on the canvas stays for the app");
    assert!(fake.uploads.borrow().is_empty());
    let inside = drop_frame(&mut app, &path, egui::pos2(1000.0, 300.0));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(inside, 0, "the panel took the drop");
    assert_eq!(fake.uploads.borrow().len(), 1);
    assert_eq!(fake.uploads.borrow()[0].0, "mặt bằng.pdf");
    assert_eq!(&*fake.uploads.borrow()[0].1, b"%PDF-1.7");
    assert_eq!(app.assistant.drafts.len(), 1);
}

#[test]
fn a_hidden_panel_takes_no_drop() {
    let fake = online();
    let mut app = app_with(&fake);
    app.assistant.rect = Some(egui::Rect::from_min_size(egui::pos2(900.0, 0.0), vec2(400.0, 700.0)));
    assert_eq!(drop_frame(&mut app, std::path::Path::new("x.pdf"), egui::pos2(1000.0, 300.0)), 1);
    assert!(fake.uploads.borrow().is_empty());
}

#[test]
fn at_most_ten_chips() {
    let fake = online();
    let mut app = app_with(&fake);
    for _ in 0..11 {
        paste_image(&mut app, png(2, 2));
    }
    assert_eq!(fake.uploads.borrow().len(), 10);
    let h = harness(app, 400.0);
    assert!(h.query_by_label("Tối đa 10 tệp mỗi tin nhắn.").is_some());
    assert_eq!(h.state().assistant.drafts.len(), 10);
    assert_eq!(h.query_all_by_label("×").count(), 10);
}

#[test]
fn an_unsupported_server_hides_the_button() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    upload_status(&fake, key, UploadStatus::Unsupported);
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Máy chủ pi-core chưa hỗ trợ đính kèm từ UbotCAD.").is_some());
    assert!(h.query_by_label("Đính kèm…").is_none());
    assert!(h.state().assistant.drafts.is_empty());
    assert_eq!(*fake.forgotten.borrow(), [key]);
    h.run_steps(2);
    assert!(h.query_by_label("Đính kèm…").is_none(), "hidden while the connection lasts");
    fake.link.set(ChatLink::Offline);
    h.run_steps(2);
    fake.link.set(ChatLink::Online);
    h.run_steps(2);
    assert!(h.query_by_label("Đính kèm…").is_some(), "a new connection may reach a newer server");
}

/// The apps install the PDF reader (io is a lower layer); the tests do the same.
fn install_pdf_reader() {
    cadcraft_engine::cmd::file::set_pdf_paths(|bytes, page| {
        cadcraft_io::pdf_read::read_paths(bytes, page)
            .map(|p| cadcraft_engine::cmd::file::PdfPaths {
                pages: p.pages,
                paths: p
                    .paths
                    .into_iter()
                    .map(|q| cadcraft_engine::cmd::file::PdfShape {
                        circle: q.circle(),
                        arc: q.arc(),
                        points: q.points,
                        bulges: q.bulges,
                        closed: q.closed,
                        color: q.style.color,
                        width: q.style.width,
                        dash: q.style.dash,
                        layer: q.style.layer,
                    })
                    .collect(),
                texts: p
                    .texts
                    .into_iter()
                    .map(|t| cadcraft_engine::cmd::file::PdfRun {
                        value: t.value,
                        at: t.at,
                        height: t.height,
                        rotation: t.rotation,
                        color: t.color,
                        layer: t.layer,
                    })
                    .collect(),
                skipped_text: p.skipped_text,
                skipped_images: p.skipped_images,
            })
            .map_err(|error| error.to_string())
    });
}

/// A one-page PDF with one 72 pt line, an uncompressed content stream and a classic xref table.
fn line_pdf() -> Vec<u8> {
    let content = "0 0 m 72 0 l S";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// Adds file `name` to the next message, ready as pi-core file `f1`; returns its key.
fn attach_ready(fake: &Fake, app: &mut CadApp, name: &str, bytes: Vec<u8>) -> u64 {
    let host = app.services.assistant.clone().unwrap();
    add_draft(&mut app.assistant, host.as_ref(), name, bytes.into());
    let key = app.assistant.drafts.last().unwrap().key;
    upload_status(fake, key, UploadStatus::Ready("f1".into()));
    key
}

fn running_id(app: &CadApp) -> Option<&str> {
    app.session.running.as_ref().map(|running| running.id.as_str())
}

#[test]
fn the_underlay_button_starts_underlay() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    attach_ready(&fake, &mut app, "plan.png", png(100, 50));
    let mut h = harness(app, 400.0);
    h.get_by_label("Đặt làm ảnh nền").click();
    h.run_steps(2);
    assert!(h.state().session.prompting());
    assert_eq!(running_id(h.state()), Some("underlay"));
    assert_eq!(h.state().assistant.drafts.len(), 1, "the chip stays for the message");
}

#[test]
fn a_finished_underlay_adds_its_line_to_the_draft() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    app.assistant.draft = "vẽ theo ảnh".into();
    let data = cadcraft_engine::cmd::file::base64_encode(&png(100, 50));
    app.run("underlay", json!({"data": data, "at": [0, 0], "width": 100, "p1": [0, 0], "p2": [10, 0], "distance": 1000})).unwrap();
    let mut h = harness(app, 400.0);
    let draft = h.state().assistant.draft.clone();
    let (first, second) = draft.split_once('\n').unwrap_or_else(|| panic!("one line: {draft:?}"));
    assert_eq!(first, "vẽ theo ảnh");
    assert!(second.starts_with("Ảnh nền image.png: góc dưới trái (0, 0), rộng 10000 × cao 5000 mm, 1 px = 100 mm"), "{second}");
    assert!(h.query_by_label("Đã đặt ảnh nền.").is_some());
    h.run_steps(2);
    assert_eq!(h.state().assistant.draft, draft, "the line is added once");
}

#[test]
fn an_uncalibrated_underlay_says_so() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    let data = cadcraft_engine::cmd::file::base64_encode(&png(100, 50));
    app.run("underlay", json!({"data": data, "at": [0, 0], "width": 100})).unwrap();
    let h = harness(app, 400.0);
    assert!(h.state().assistant.draft.starts_with("Ảnh nền image.png: "), "an empty draft takes the line alone");
    assert!(h.query_by_label("Đã đặt ảnh nền (chưa hiệu chỉnh tỷ lệ).").is_some());
}

#[test]
fn the_pdf_button_starts_pdfimport() {
    install_pdf_reader();
    let fake = online();
    let mut app = app_with_drawing(&fake);
    attach_ready(&fake, &mut app, "plan.pdf", line_pdf());
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Đặt làm ảnh nền").is_none(), "a PDF is not a picture");
    h.get_by_label("Nhập nét PDF").click();
    h.run_steps(2);
    assert!(h.state().session.prompting());
    assert_eq!(running_id(h.state()), Some("pdfimport"));
}

#[test]
fn no_tab_means_no_underlay() {
    let fake = online();
    let mut app = app_with(&fake);
    attach_ready(&fake, &mut app, "plan.png", png(100, 50));
    let mut h = harness(app, 400.0);
    h.get_by_label("Đặt làm ảnh nền").click();
    h.run_steps(2);
    assert!(h.query_by_label("Mở một bản vẽ trước.").is_some());
    assert_eq!(running_id(h.state()), None);
}

#[test]
fn insert_pdf_import_picks_a_pdf_and_starts_pdfimport() {
    install_pdf_reader();
    let fake = online();
    let dir = scratch_dir("pdfimport");
    let path = dir.join("mặt bằng.pdf");
    std::fs::write(&path, line_pdf()).unwrap();
    let picked = path.to_string_lossy().into_owned();
    let kinds = Rc::new(RefCell::new(Vec::new()));
    let log = kinds.clone();
    let mut app = app_with_drawing(&fake);
    app.services.pick_open_kind = Some(Box::new(move |kind: &crate::FileKind| {
        log.borrow_mut().push(kind.extensions.to_vec());
        Some(picked.clone())
    }));
    let insert = crate::menus::tree(&app).into_iter().find(|(menu, _)| menu == "Insert").map(|(_, entries)| entries).unwrap_or_default();
    assert!(insert.iter().any(|entry| matches!(entry, Entry::Item { id, label, .. } if id == "ui.pdfimport" && label == "PDF Import...")));
    crate::menus::activate(&mut app, "ui.pdfimport");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(*kinds.borrow(), [vec!["pdf"]]);
    assert_eq!(running_id(&app), Some("pdfimport"));
}

fn scale_card(submitted: Option<&str>) -> FormCard {
    FormCard {
        instance_id: "i1".into(),
        form_id: "F-CAD-DRAWING-START".into(),
        title: "Thông tin bản vẽ".into(),
        fields: vec![FormField {
            id: "cad.scale".into(),
            label: "Tỷ lệ bản vẽ".into(),
            kind: FieldKind::Enum,
            unit: None,
            options: vec![("1:100".into(), "1:100".into())],
            why: "AI dùng tỷ lệ…".into(),
            allow_unknown: true,
            allow_not_applicable: false,
        }],
        known: Vec::new(),
        submitted: submitted.map(str::to_owned),
    }
}

fn show_card(fake: &Fake, card: FormCard) {
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::Form(card)];
    }
}

/// The card's "Gửi": the input below the chat has one too.
fn card_send<'a>(h: &'a Harness<'_, CadApp>) -> egui_kittest::Node<'a> {
    h.query_all_by_label("Gửi").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap()
}

#[test]
fn cad_task_card_confirms_only_after_missing_fields_are_resolved() {
    for (state, ready) in [("CLARIFY", false), ("CLARIFY", true), ("BLOCKED", false), ("BLOCKED", true)] {
        let fake = online();
        fake.cards.borrow_mut().push(json!({"id":"task1","revision":2,"title":"TSK-0179","state":state,"canConfirm":ready}));

        let mut h = harness(app_with(&fake), 400.0);
        assert_eq!(h.query_by_role_and_label(Role::Button, "Xác nhận").is_some(), ready);
        assert!(h.query_by_label("Bắt đầu").is_none());
        if ready {
            h.get_by_role_and_label(Role::Button, "Xác nhận").click();
            h.run_steps(2);
            assert_eq!(*fake.actions.borrow(), [json!({"action":"confirm","taskId":"task1","revision":2,"values":{}})]);
        }
    }
}

#[test]
fn cad_task_card_fields_and_confirmation_are_visible_without_editing() {
    let fake = online();
    fake.cards.borrow_mut().push(json!({"id":"task1","revision":1,"title":"TSK-0179","state":"NEW","status":"Chờ xác nhận","drawing":"Test.dwg",
        "fields":[{"key":"pih_0179_1","label":"DWG/DXF","value":"Test.dwg"},{"key":"pih_0179_2","label":"layer profile","value":"LPC"},{"key":"pih_0179_3","label":"phạm vi","value":"Tầng 1"}]}));
    let mut h = harness(app_with(&fake), 400.0);
    for label in ["TSK-0179", "DWG/DXF", "layer profile", "LPC", "phạm vi", "Tầng 1", "Chỉnh sửa"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Bắt đầu").is_none());
    assert!(fake.actions.borrow().is_empty());
    h.get_by_role_and_label(Role::Button, "Xác nhận").click();
    h.run_steps(2);
    assert_eq!(*fake.actions.borrow(), [json!({"action":"confirm","taskId":"task1","revision":1,"values":{}})]);
}

fn task_template() -> Value {
    json!({"id":"TSK-0179","title":"Kiểm tra layer","output":"Báo cáo layer","criteria":"","fields":[
        {"key":"pih_0179_1","label":"Bản vẽ","fixed":true,"value":"Tầng 1.dwg"},
        {"key":"pih_0179_2","label":"Phạm vi","fixed":false,"value":""}]})
}

/// The task form open on chat `c1` with [`task_template`] picked.
fn picked_task_form(fake: &Rc<Fake>) -> Harness<'static, CadApp> {
    *fake.catalog.borrow_mut() = (Some(vec![task_template()]), false, None);
    let mut h = harness(app_with(fake), 400.0);
    h.get_by_label("Giao việc").click();
    h.run_steps(2);
    assert_eq!(fake.catalog_loads.get(), 1, "opening the form asks for the templates");
    assert!(h.query_by_label("Giao việc theo mẫu").is_some());
    assert!(h.query_by_label("Đầu ra: Báo cáo layer").is_some());
    h.get_by_role_and_label(Role::Button, "TSK-0179 · Kiểm tra layer").click();
    h.run_steps(2);
    h
}

#[test]
fn the_task_form_fills_a_template_and_creates_its_task() {
    let fake = online();
    let mut h = picked_task_form(&fake);
    for label in ["Mô tả yêu cầu", "Bản vẽ", "Tầng 1.dwg", "Phạm vi", "Hủy", "Quay lại"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_role_and_label(Role::MultilineTextInput, "Bản vẽ").is_none(), "the drawing's name is only shown");
    assert!(disabled(&h, "Tạo phiếu"), "a field is empty");
    h.get_by_role_and_label(Role::MultilineTextInput, "Phạm vi").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::MultilineTextInput, "Phạm vi").type_text("Tầng 1");
    h.run_steps(2);
    assert!(!disabled(&h, "Tạo phiếu"));
    h.get_by_label("Tạo phiếu").click();
    h.run_steps(2);
    assert_eq!(*fake.created.borrow(), [("TSK-0179".to_owned(), String::new(), json!({"pih_0179_2":"Tầng 1"}))]);
    assert!(h.query_by_label("Mô tả yêu cầu").is_some(), "the form waits for pi-core");
    fake.catalog.borrow_mut().1 = false;
    fake.cards.borrow_mut().push(json!({"id":"task1","revision":1,"title":"TSK-0179 · Kiểm tra layer","state":"NEW","canConfirm":true}));
    h.run_steps(2);
    assert!(h.query_by_label("Giao việc theo mẫu").is_none(), "back to the chat");
    assert!(h.query_by_role_and_label(Role::Button, "Xác nhận").is_some(), "the new card shows");
}

#[test]
fn a_refused_task_keeps_the_form_and_shows_why() {
    let fake = online();
    let mut h = picked_task_form(&fake);
    h.get_by_role_and_label(Role::MultilineTextInput, "Phạm vi").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::MultilineTextInput, "Phạm vi").type_text("Tầng 1");
    h.run_steps(2);
    h.get_by_label("Tạo phiếu").click();
    h.run_steps(2);
    *fake.catalog.borrow_mut() = (Some(vec![task_template()]), false, Some("Hãy mở đúng bản vẽ của phiếu.".into()));
    h.run_steps(2);
    assert!(h.query_by_label("Hãy mở đúng bản vẽ của phiếu.").is_some());
    assert_eq!(
        h.get_by_role_and_label(Role::MultilineTextInput, "Phạm vi").accesskit_node().value().as_deref(),
        Some("Tầng 1"),
        "what was typed stays"
    );
    assert!(!disabled(&h, "Tạo phiếu"));
}

#[test]
fn the_task_form_says_when_pi_core_cannot_or_has_no_template() {
    let fake = online();
    *fake.catalog.borrow_mut() = (None, false, None);
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_label("Giao việc").click();
    h.run_steps(2);
    assert!(h.query_by_label("Máy chủ PI chưa hỗ trợ giao việc theo mẫu.").is_some());
    *fake.catalog.borrow_mut() = (Some(Vec::new()), false, None);
    h.run_steps(2);
    assert!(h.query_by_label("Chưa có mẫu giao việc nào bạn dùng được trong ứng dụng này.").is_some());
    h.get_by_label("Quay lại").click();
    h.run_steps(2);
    assert!(h.query_by_label("Giao việc theo mẫu").is_none());
}

#[test]
fn a_new_chat_shows_the_templates_at_once() {
    let fake = online();
    *fake.current.borrow_mut() = Some(Conversation::default());
    *fake.catalog.borrow_mut() = (Some(vec![task_template()]), false, None);
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_label("Giao việc").click();
    h.run_steps(2);
    assert_eq!(fake.catalog_loads.get(), 1, "asked without a first message");
    assert!(h.query_by_role_and_label(Role::Button, "TSK-0179 · Kiểm tra layer").is_some());
    assert!(fake.sent.borrow().is_empty(), "nothing is sent for the user");
    // The task made here opens the chat: the form gives way to it.
    *fake.current.borrow_mut() = Some(Conversation { id: Some("s1".into()), ..Conversation::default() });
    h.run_steps(2);
    assert!(h.query_by_label("Giao việc theo mẫu").is_none(), "back to the chat it opened");
}

#[test]
fn a_card_follows_pi_cores_can_edit() {
    let fake = online();
    fake.cards.borrow_mut().push(json!({"id":"task1","revision":1,"title":"TSK-0120","state":"FAILED","canEdit":true,"canConfirm":true}));
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_role_and_label(Role::Button, "Chỉnh sửa").is_some());
    assert!(h.query_by_role_and_label(Role::Button, "Xác nhận").is_some());
}

/// A V4 template (`tasks.catalog_v4`): a group, risk, and fields by section and kind.
fn v4_task_template() -> Value {
    json!({"id":"STR-14","title":"Vẽ mặt bằng kết cấu","output":"Bản vẽ kết cấu","criteria":"Đúng lưới trục","group":"Kết cấu","risk":"R3",
        "review":"Q1 tự kiểm","fields":[
        {"key":"pih_0179_1","label":"Bản vẽ","value":"Tầng 1.dwg","fixed":true,"required":false,"section":"main","kind":"text"},
        {"key":"pih_str14_scope","label":"Phạm vi","value":"Toàn bộ","fixed":false,"required":false,"section":"main","kind":"choice",
            "options":["Toàn bộ","Theo nhóm"]},
        {"key":"pih_str14_due","label":"Hạn hoàn thành","value":"","fixed":false,"required":false,"section":"main","kind":"date"},
        {"key":"pih_str14_axes","label":"Lưới trục","value":"","fixed":false,"required":true,"section":"input","kind":"text"},
        {"key":"pih_str14_stage","label":"Giai đoạn","value":"","fixed":false,"required":false,"section":"more","kind":"text"}]})
}

#[test]
fn the_v4_task_form_groups_templates_folds_inputs_and_checks_dates() {
    let fake = online();
    *fake.catalog.borrow_mut() =
        (Some(vec![v4_task_template(), json!({"id":"ARC-01","title":"Mặt bằng kiến trúc","group":"Kiến trúc","risk":"R4"})]), false, None);
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_label("Giao việc").click();
    h.run_steps(2);
    assert!(h.query_by_label("Kết cấu (1)").is_some() && h.query_by_label("Kiến trúc (1)").is_some(), "groups with their counts");
    assert!(h.query_by_label("R4").is_some());
    h.get_by_role_and_label(Role::Button, "STR-14 · Vẽ mặt bằng kết cấu").click();
    h.run_steps(2);
    for label in
        ["Rủi ro R3 · Q1 tự kiểm", "Phạm vi", "Hạn hoàn thành", "Dữ liệu đầu vào (1)", "Thêm chi tiết", "Tiêu chí nghiệm thu: Đúng lưới trục"]
    {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Lưới trục").is_none(), "inputs start folded");
    assert!(h.query_by_label("Giai đoạn").is_none(), "more starts folded");
    assert!(!disabled(&h, "Tạo phiếu"), "inputs may come later");
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").type_text("2026-12-3");
    h.run_steps(2);
    assert!(disabled(&h, "Tạo phiếu"), "not a YYYY-MM-DD date");
    assert!(h.query_by_label("Ngày dạng YYYY-MM-DD").is_some());
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").type_text("1");
    h.run_steps(2);
    assert!(!disabled(&h, "Tạo phiếu"));
    assert!(h.query_by_label("Ngày dạng YYYY-MM-DD").is_none());
    h.get_by_label("Tạo phiếu").click();
    h.run_steps(2);
    assert_eq!(
        *fake.created.borrow(),
        [(
            "STR-14".to_owned(),
            String::new(),
            json!({"pih_str14_scope":"Toàn bộ","pih_str14_due":"2026-12-31","pih_str14_axes":"","pih_str14_stage":""})
        )]
    );
}

#[test]
fn a_v4_card_missing_inputs_edits_with_them_open_and_saves_once_filled() {
    let fake = online();
    let mut card = v4_task_template();
    card["id"] = json!("task1");
    card["revision"] = json!(2);
    card["state"] = json!("CLARIFY");
    card["title"] = json!("STR-14 · Vẽ mặt bằng kết cấu");
    card["warning"] = json!("Thiếu: Lưới trục");
    fake.cards.borrow_mut().push(card);
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Rủi ro R3 · Q1 tự kiểm").is_some());
    assert!(h.query_by_label("Giai đoạn").is_none(), "an optional empty field says nothing on the card");
    h.get_by_role_and_label(Role::Button, "Chỉnh sửa").click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::MultilineTextInput, "Lưới trục").is_some(), "the inputs open: the card misses one");
    assert!(disabled(&h, "Lưu thay đổi"), "a required input is empty");
    h.get_by_role_and_label(Role::MultilineTextInput, "Lưới trục").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::MultilineTextInput, "Lưới trục").type_text("A-D");
    h.run_steps(2);
    assert!(!disabled(&h, "Lưu thay đổi"));
    h.get_by_label("Lưu thay đổi").click();
    h.run_steps(2);
    assert_eq!(
        *fake.actions.borrow(),
        [json!({"action":"edit","taskId":"task1","revision":2,
            "values":{"pih_str14_scope":"Toàn bộ","pih_str14_due":"","pih_str14_axes":"A-D","pih_str14_stage":""}})]
    );
}

/// A form 3 template (`tasks.form_v3`): typed fields, a file input, an attach one, and a quick date.
fn form3_task_template() -> Value {
    json!({"id":"STR-14","title":"Vẽ mặt bằng kết cấu","output":"Bản vẽ kết cấu","group":"Kết cấu","risk":"R3","form":3,"fields":[
        {"key":"pih_0179_1","label":"Bản vẽ","value":"Tầng 1.dwg","fixed":true,"required":false,"section":"main","kind":"text"},
        {"key":"scope","label":"Phạm vi","value":"Toàn bộ","required":false,"section":"main","kind":"choice",
            "options":["Toàn bộ","Theo nhóm"]},
        {"key":"which","label":"Nhóm hoặc đối tượng","value":"","required":false,"section":"main","kind":"text",
            "showWhen":{"key":"scope","values":["Theo nhóm"]}},
        {"key":"due","label":"Hạn hoàn thành","value":"","required":false,"section":"main","kind":"date"},
        {"key":"arch","label":"Hồ sơ kiến trúc","value":"","required":true,"section":"input","kind":"file","hint":"DWG/PDF/IFC"},
        {"key":"load","label":"Tải trọng","value":"","required":true,"section":"input","kind":"number","unit":"kN/m²","attach":true},
        {"key":"grade","label":"Cấp bê tông","value":"","required":false,"section":"input","kind":"text","suggest":["B25","B30"]},
        {"key":"parts","label":"Cấu kiện","value":"","required":false,"section":"input","kind":"multi","options":["Dầm","Sàn","Cột"]}]})
}

/// A panel tall enough for a whole form 3 form: a click reaches only what is scrolled into view.
fn tall_harness(app: CadApp, width: f32) -> Harness<'static, CadApp> {
    let mut h = Harness::builder().with_size(vec2(width, 2000.0)).build_ui_state(|ui, app: &mut CadApp| body(app, ui), app);
    h.run_steps(3);
    h
}

/// The form 3 form open on chat `c1`, its template picked, with `app`'s picker.
fn picked_form3(fake: &Rc<Fake>, app: CadApp, width: f32) -> Harness<'static, CadApp> {
    *fake.catalog.borrow_mut() = (Some(vec![form3_task_template()]), false, None);
    let mut h = tall_harness(app, width);
    h.get_by_label("Giao việc").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "STR-14 · Vẽ mặt bằng kết cấu").click();
    h.run_steps(2);
    h
}

#[test]
fn the_form_3_form_shows_typed_fields_with_its_inputs_open() {
    let fake = online();
    let mut h = picked_form3(&fake, app_with(&fake), 400.0);
    for label in [
        "Hồ sơ đầu vào (đã có 0/4)",
        "Có thể bổ sung sau; cần đủ trước khi xác nhận.",
        "Hồ sơ kiến trúc",
        "Tải trọng",
        "kN/m²",
        "Cấp bê tông",
        "Gợi ý:",
        "Dầm",
        "Tệp đính kèm cho cả phiếu",
        "Hôm nay",
        "Cuối tháng",
        "DWG/PDF/IFC",
        "Đính kèm",
    ] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Nhóm hoặc đối tượng").is_none(), "shown only for a scope but Toàn bộ");
    assert!(h.query_by_role_and_label(Role::TextInput, "Bản vẽ").is_none(), "the drawing stays pinned");
    assert!(!disabled(&h, "Tạo phiếu"), "the inputs may come later");
    h.get_by_role_and_label(Role::Button, "B30").click();
    h.run_steps(2);
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Cấp bê tông").accesskit_node().value().as_deref(),
        Some("B30"),
        "a suggestion fills the box"
    );
    assert!(h.query_by_label("Hồ sơ đầu vào (đã có 1/4)").is_some());
    h.get_by_role_and_label(Role::CheckBox, "Cột").click();
    h.run_steps(1);
    h.get_by_role_and_label(Role::CheckBox, "Dầm").click();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Tải trọng").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Tải trọng").type_text("2,5 kN");
    h.run_steps(2);
    assert!(h.query_by_label("Số không hợp lệ").is_some());
    assert!(disabled(&h, "Tạo phiếu"), "a wrong number");
    for _ in 0..3 {
        h.key_press(Key::Backspace);
        h.run_steps(1);
    }
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").type_text("31/12/202");
    h.run_steps(2);
    assert!(h.query_by_label("Ngày dạng dd/mm/yyyy").is_some(), "not a day yet");
    assert!(disabled(&h, "Tạo phiếu"));
    h.get_by_role_and_label(Role::TextInput, "Hạn hoàn thành").type_text("6");
    h.run_steps(2);
    assert!(!disabled(&h, "Tạo phiếu"));
    h.get_by_label("Tạo phiếu").click();
    h.run_steps(2);
    let created = fake.created.borrow();
    assert_eq!(created[0].2["due"], "2026-12-31", "sent YYYY-MM-DD");
    assert_eq!(created[0].2["parts"], "Dầm; Cột", "the options' order");
    assert_eq!(created[0].2["load"], "2,5", "a number as typed");
    assert_eq!(created[0].2["grade"], "B30");
    assert!(created[0].2.get("pih_0179_1").is_none(), "the pinned drawing is not sent");
    assert_eq!(*fake.created_files.borrow(), [Vec::<Value>::new()], "form 3 goes with its files (none here)");
}

#[test]
fn the_form_3_form_takes_picked_and_chat_files_and_waits_until_they_are_read() {
    let fake = online();
    let dir = scratch_dir("task-files");
    let path = dir.join("KT-01.pdf");
    std::fs::write(&path, b"%PDF-1.7").unwrap();
    let picked = path.to_string_lossy().into_owned();
    let mut app = app_with(&fake);
    app.services.pick_open_many = Some(Box::new(move |_: &crate::FileKind| vec![picked.clone()]));
    // A file already attached in the chat's box.
    let chat_key = attach_pdf(&mut app);
    upload_status(&fake, chat_key, UploadStatus::Ready("f-chat".into()));
    let mut h = picked_form3(&fake, app, 400.0);
    assert!(h.state().assistant.drafts.is_empty(), "the chat's file moved into the form");
    assert!(h.query_by_label("Đã lấy 1 tệp đang đính kèm ở ô chat.").is_some());
    assert!(h.query_by_label("plan.pdf · 8 B").is_some());
    // "Chọn tệp…" of Hồ sơ kiến trúc (the first), then the task's own.
    h.query_all_by_label("Chọn tệp…").next().unwrap().click();
    h.run_steps(2);
    std::fs::remove_dir_all(&dir).unwrap();
    let key = fake.uploads.borrow().len() as u64;
    assert_eq!(fake.uploads.borrow().last().unwrap().0, "KT-01.pdf");
    assert!(h.query_by_label("Đang tải tệp…").is_some());
    assert!(disabled(&h, "Tạo phiếu"), "a file still goes up");
    upload_status(&fake, key, UploadStatus::Processing);
    h.run_steps(2);
    assert!(h.query_by_label("Đang đọc…").is_some(), "pi-core still reads it");
    assert!(disabled(&h, "Tạo phiếu"));
    upload_status(&fake, key, UploadStatus::Ready("f-kt".into()));
    h.run_steps(2);
    assert!(h.query_by_label("Đang tải tệp…").is_none());
    assert!(h.query_by_label("Hồ sơ đầu vào (đã có 1/4)").is_some(), "a file answers its field");
    h.get_by_label("Tạo phiếu").click();
    h.run_steps(2);
    assert_eq!(
        *fake.created_files.borrow(),
        [vec![json!({"id": "f-chat", "field": null}), json!({"id": "f-kt", "field": "arch"})]],
        "the task's own file and the field's"
    );
    fake.catalog.borrow_mut().1 = false;
    h.run_steps(2);
    assert!(h.query_by_label("Giao việc theo mẫu").is_none(), "back to the chat");
    assert!(h.state().assistant.drafts.is_empty(), "the files are the task's now");
    let mut forgotten = fake.forgotten.borrow().clone();
    forgotten.sort_unstable();
    assert_eq!(forgotten, [chat_key, key]);
}

#[test]
fn a_form_closed_unsent_gives_the_files_back_to_the_chat() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    let mut h = picked_form3(&fake, app, 400.0);
    assert!(h.state().assistant.drafts.is_empty());
    h.get_by_label("Quay lại").click();
    h.run_steps(2);
    assert_eq!(h.state().assistant.drafts.iter().map(|draft| draft.key).collect::<Vec<_>>(), [key], "back in the chat's box");
    assert!(fake.forgotten.borrow().is_empty());
}

#[test]
fn a_narrow_form_3_form_has_no_horizontal_scroll() {
    let fake = online();
    let mut app = app_with(&fake);
    let key = attach_pdf(&mut app);
    app.assistant.drafts[0].name = "Ho-so-kien-truc-mat-bang-tang-1-phuong-an-dieu-chinh-lan-3.pdf".into();
    upload_status(&fake, key, UploadStatus::Processing);
    let h = picked_form3(&fake, app, 280.0);
    let wide: Vec<String> = h
        .query_all_by(|_| true)
        .filter(|node| node.accesskit_node().bounding_box().is_some())
        .filter(|node| node.rect().right() > 280.5 || node.rect().left() < -0.5)
        .map(|node| format!("{:?} {:?} {:?}", node.accesskit_node().role(), node.accesskit_node().label(), node.rect()))
        .collect();
    assert!(wide.is_empty(), "wider than the panel:\n{}", wide.join("\n"));
}

#[test]
fn a_form_3_card_lists_its_files_and_its_edit_sends_the_whole_list() {
    let fake = online();
    let mut card = form3_task_template();
    card["id"] = json!("task1");
    card["revision"] = json!(3);
    card["state"] = json!("CLARIFY");
    card["title"] = json!("STR-14 · Vẽ mặt bằng kết cấu");
    card["files"] = json!([{"id":"f-1","name":"KT.pdf","size":2048,"field":"arch"},{"id":"f-2","name":"Ảnh hiện trạng.png","size":10,"field":null}]);
    fake.cards.borrow_mut().push(card);
    let mut h = tall_harness(app_with(&fake), 400.0);
    for label in ["Hồ sơ kiến trúc", "KT.pdf · 2 KB", "Tệp của phiếu", "Ảnh hiện trạng.png · 10 B"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    h.get_by_role_and_label(Role::Button, "Chỉnh sửa").click();
    h.run_steps(2);
    assert!(h.query_by_label("Hồ sơ đầu vào (đã có 1/4)").is_some(), "its file answers Hồ sơ kiến trúc");
    h.get_by_role_and_label(Role::TextInput, "Tải trọng").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Tải trọng").type_text("3");
    h.run_steps(2);
    assert!(!disabled(&h, "Lưu thay đổi"));
    // Drop the task's own picture: × of its chip (the second).
    h.query_all_by_label("×").nth(1).unwrap().click();
    h.run_steps(2);
    assert!(h.query_by_label("Ảnh hiện trạng.png · 10 B").is_none());
    h.get_by_label("Lưu thay đổi").click();
    h.run_steps(2);
    let actions = fake.actions.borrow();
    assert_eq!(actions[0]["action"], "edit");
    assert_eq!(actions[0]["values"]["load"], "3");
    assert_eq!(actions[0]["files"], json!([{"id": "f-1", "field": "arch"}]), "the whole list, the dropped one left out");
}

#[test]
fn the_card_shows_fields_why_and_choices() {
    let fake = online();
    show_card(&fake, scale_card(None));
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Thông tin bản vẽ").is_some());
    assert!(h.query_by_label("Tỷ lệ bản vẽ").is_some());
    assert!(h.query_by_label("Vì sao cần: AI dùng tỷ lệ…").is_some());
    assert!(h.query_by_role_and_label(Role::CheckBox, "Chưa biết").is_some());
    assert!(h.query_by_label("Không áp dụng").is_none(), "the field does not allow it");
    assert!(h.query_by_role_and_label(Role::RadioButton, "1:100").is_some(), "a few options are radios");
    assert_eq!(h.query_all_by_label("Gửi").count(), 2, "the card's and the input's");
}

#[test]
fn gui_submit_calls_the_host() {
    let fake = online();
    show_card(&fake, scale_card(None));
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_role_and_label(Role::RadioButton, "1:100").click();
    h.run_steps(2);
    card_send(&h).click();
    h.run_steps(2);
    assert_eq!(*fake.forms.borrow(), [("i1".to_owned(), json!({"cad.scale": {"status": "USER_CONFIRMED", "value": "1:100"}}))]);
    fake.form_states.borrow_mut().insert("i1".into(), FormState::Sending);
    h.run_steps(2);
    assert!(card_send(&h).accesskit_node().is_disabled(), "no second answer while one is sent");
    fake.form_states.borrow_mut().insert("i1".into(), FormState::Failed("Mất kết nối pi-core.".into()));
    h.run_steps(2);
    assert!(!card_send(&h).accesskit_node().is_disabled());
    assert!(h.query_by_label("Mất kết nối pi-core.").is_some(), "the failure shows under the button");
}

#[test]
fn field_errors_show_under_their_field() {
    let fake = online();
    show_card(&fake, scale_card(None));
    fake.form_states.borrow_mut().insert("i1".into(), FormState::Invalid(vec![("cad.scale".into(), "Chưa trả lời trường này.".into())]));
    let h = harness(app_with(&fake), 400.0);
    let error = h.get_by_label("Chưa trả lời trường này.").rect();
    assert!(error.top() > h.get_by_label("Tỷ lệ bản vẽ").rect().bottom());
    assert!(error.bottom() < card_send(&h).rect().top());
}

#[test]
fn a_submitted_card_is_read_only() {
    let fake = online();
    show_card(&fake, scale_card(Some("Đã điền Thông tin bản vẽ:\n- Tỷ lệ bản vẽ: 1:100")));
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Tỷ lệ bản vẽ: 1:100").is_some());
    assert!(h.query_by_label("Đã gửi").is_some());
    assert_eq!(h.query_all_by_label("Gửi").count(), 1, "only the input's");
    assert!(h.query_by_role(Role::RadioButton).is_none());
    assert!(h.query_by_label("Chưa biết").is_none());
}

#[test]
fn levels_follow_the_level_count() {
    let fake = online();
    let field = |id: &str, label: &str, kind: FieldKind| FormField {
        id: id.into(),
        label: label.into(),
        kind,
        unit: (kind == FieldKind::Levels).then_some("mm".into()),
        options: Vec::new(),
        why: "AI dựng các tầng.".into(),
        allow_unknown: true,
        allow_not_applicable: false,
    };
    show_card(
        &fake,
        FormCard {
            instance_id: "i1".into(),
            form_id: "F-BIM-MODEL-START".into(),
            title: "Thông tin mô hình".into(),
            fields: vec![field("bim.level_count", "Số tầng", FieldKind::Number), field("bim.level_heights", "Chiều cao tầng", FieldKind::Levels)],
            known: vec![("bim.level_count".into(), "2".into())],
            submitted: None,
        },
    );
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Chiều cao tầng (mm)").is_some());
    assert!(h.query_by_label("Tầng 2").is_some());
    assert!(h.query_by_label("Tầng 3").is_none());
    h.state_mut().assistant.forms.get_mut("i1").unwrap().get_mut("bim.level_count").unwrap().text = "3".into();
    h.run_steps(2);
    for label in ["Tầng 1", "Tầng 2", "Tầng 3"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    assert!(h.query_by_label("Tầng 4").is_none());
}

#[test]
fn a_file_field_uploads_through_the_host() {
    let fake = online();
    show_card(
        &fake,
        FormCard {
            instance_id: "i1".into(),
            form_id: "F-CAD-DRAWING-START".into(),
            title: "Thông tin bản vẽ".into(),
            fields: vec![FormField {
                id: "cad.reference_files".into(),
                label: "Tài liệu tham khảo".into(),
                kind: FieldKind::File,
                unit: None,
                options: Vec::new(),
                why: "AI vẽ theo bản phác.".into(),
                allow_unknown: false,
                allow_not_applicable: true,
            }],
            known: Vec::new(),
            submitted: None,
        },
    );
    let dir = scratch_dir("form-file");
    let path = dir.join("plan.png");
    std::fs::write(&path, png(20, 10)).unwrap();
    let picked = path.to_string_lossy().into_owned();
    let mut app = app_with(&fake);
    app.services.pick_open_many = Some(Box::new(move |_: &crate::FileKind| vec![picked.clone()]));
    let mut h = harness(app, 400.0);
    h.get_by_label("Chọn tệp…").click();
    h.run_steps(2);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(fake.uploads.borrow().iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["plan.png"]);
    assert!(h.query_by_label("Đang tải lên…").is_some(), "the file's chip");
    assert!(card_send(&h).accesskit_node().is_disabled(), "the upload has not finished");
    fake.upload_states
        .borrow_mut()
        .insert(1, Upload { name: "plan.png".into(), mime: "image/png".into(), size: 3, sent: 0, status: UploadStatus::Ready("f1".into()) });
    h.run_steps(2);
    assert!(h.query_by_label("plan.png · 3 B").is_some());
    card_send(&h).click();
    h.run_steps(2);
    assert_eq!(*fake.forms.borrow(), [("i1".to_owned(), json!({"cad.reference_files": {"status": "USER_CONFIRMED", "value": ["f1"]}}))]);
}

fn drafter_task(status: DelegateStatus) -> DelegateTask {
    DelegateTask {
        agent: "cad-drafter".into(),
        region: None,
        status,
        steps: Vec::new(),
        started_ms: None,
        elapsed_ms: None,
        answer: "Đã vẽ xong vùng T1.".into(),
    }
}

fn show_delegate(fake: &Fake, task: DelegateTask) {
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::Delegate(DelegateCard { call_id: "t1".into(), tasks: vec![task] })];
    }
}

#[test]
fn a_running_task_shows_agent_steps_and_elapsed() {
    let fake = online();
    let task = DelegateTask {
        started_ms: Some(crate::now_ms() as u64 - 42_000),
        steps: vec![("cad_apply".into(), StepStatus::Done)],
        ..drafter_task(DelegateStatus::Running)
    };
    show_delegate(&fake, task);
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Đang giao cho cad-drafter…").is_some());
    assert!(h.query_by_label("cad_apply ✓").is_some());
    assert!(h.query_by_label("0:42").is_some() || h.query_by_label("0:43").is_some());
    assert!(h.query_by_label("Đã vẽ xong vùng T1.").is_none());
}

#[test]
fn an_ended_task_shows_status_and_duration() {
    let fake = online();
    show_delegate(&fake, DelegateTask { elapsed_ms: Some(102_000), ..drafter_task(DelegateStatus::Completed) });
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("cad-drafter: xong sau 1:42").is_some());
}

#[test]
fn partial_shows_its_reason() {
    let fake = online();
    show_delegate(&fake, drafter_task(DelegateStatus::Partial(Some("quota".into()))));
    let h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("cad-drafter: dở (hết hạn mức)").is_some());
}

#[test]
fn only_the_last_four_steps_show() {
    let fake = online();
    let steps = (1..=6).map(|n| (format!("step{n}"), StepStatus::Done)).collect();
    show_delegate(&fake, DelegateTask { steps, ..drafter_task(DelegateStatus::Running) });
    let h = harness(app_with(&fake), 400.0);
    let shown: Vec<bool> = (1..=6).map(|n| h.query_by_label(&format!("step{n} ✓")).is_some()).collect();
    assert_eq!(shown, [false, false, true, true, true, true]);
    assert!(h.query_by_label("6 bước").is_some());
}

#[test]
fn click_expands_the_answer() {
    let fake = online();
    show_delegate(&fake, drafter_task(DelegateStatus::Completed));
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Đã vẽ xong vùng T1.").is_none());
    h.get_by_label("cad-drafter: xong").click();
    h.run_steps(2);
    assert!(h.query_by_label("Đã vẽ xong vùng T1.").is_some());
    h.get_by_label("cad-drafter: xong").click();
    h.run_steps(2);
    assert!(h.query_by_label("Đã vẽ xong vùng T1.").is_none());
}

/// The chat shows picture `plan.png` (pi-core file `img`).
fn show_picture(fake: &Fake) {
    fake.files.borrow_mut().insert("img".into(), FileFetch::Ready(png(200, 100).into(), "image/png".into()));
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::File { id: "img".into(), name: "plan.png".into(), mime: "image/png".into(), size: 1000 }];
    }
}

#[test]
fn clicking_a_picture_opens_the_viewer() {
    let fake = online();
    show_picture(&fake);
    let mut h = harness(app_with(&fake), 400.0);
    assert_eq!(h.query_all_by_label("plan.png").count(), 0);
    h.get_by_role(Role::Image).click();
    h.run_steps(2);
    assert!(h.query_all_by_label("plan.png").count() > 0, "a window titled with the file name");
    for label in ["Vừa khung", "Lưu ảnh…", "Đặt làm ảnh nền"] {
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
}

#[test]
fn the_viewer_places_the_picture_as_underlay() {
    let fake = online();
    show_picture(&fake);
    let mut h = harness(app_with_drawing(&fake), 400.0);
    h.get_by_role(Role::Image).click();
    h.run_steps(2);
    h.get_by_label("Đặt làm ảnh nền").click();
    h.run_steps(2);
    assert_eq!(running_id(h.state()), Some("underlay"));
}

fn two_chats(fake: &Fake) {
    *fake.chats.borrow_mut() = vec![
        ChatSummary {
            id: "c1".into(),
            title: "Nhà phố".into(),
            updated: "2026-11-20T08:00:00Z".into(),
            this_drawing: false,
            ..ChatSummary::default()
        },
        ChatSummary {
            id: "c2".into(),
            title: "Biệt thự".into(),
            updated: "2026-11-19T08:00:00Z".into(),
            this_drawing: false,
            ..ChatSummary::default()
        },
    ];
}

/// The panel with chats `Nhà phố` (open) and `Biệt thự`, showing the chat list.
fn chat_history(fake: &Rc<Fake>) -> Harness<'static, CadApp> {
    two_chats(fake);
    let mut h = harness(app_with(fake), 400.0);
    h.get_by_label("Lịch sử chat").click();
    h.run_steps(2);
    h
}

fn type_in_search(h: &mut Harness<'_, CadApp>, text: &str) {
    h.get_by_role(Role::TextInput).focus();
    h.run_steps(1);
    h.get_by_role(Role::TextInput).type_text(text);
    h.run_steps(2);
}

#[test]
fn typing_filters_titles() {
    let fake = online();
    let mut h = chat_history(&fake);
    assert!(h.query_by_label("Biệt thự").is_some());
    type_in_search(&mut h, "phố");
    assert!(h.query_by_label("Nhà phố").is_some());
    assert!(h.query_by_label("Biệt thự").is_none());
}

#[test]
fn enter_searches_and_hits_show_their_snippet() {
    let fake = online();
    let mut h = chat_history(&fake);
    type_in_search(&mut h, "cầu thang");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(*fake.searches.borrow(), ["cầu thang"]);
    *fake.hits.borrow_mut() = Some(vec![SearchHit { id: "c2".into(), title: "Biệt thự".into(), snippet: "…cầu thang gỗ…".into() }]);
    h.run_steps(2);
    assert!(h.query_by_label("Biệt thự").is_some());
    assert!(h.query_by_label("…cầu thang gỗ…").is_some());
    h.get_by_label("Biệt thự").click();
    h.run_steps(2);
    assert_eq!(*fake.opened.borrow(), [Some("c2".to_owned())]);
}

#[test]
fn rename_saves_on_enter() {
    let fake = online();
    let mut h = chat_history(&fake);
    h.get_by_label("Nhà phố").click_secondary();
    h.run_steps(2);
    h.get_by_label("Đổi tên").click();
    h.run_steps(2);
    let focused = h.query_all_by_role(Role::TextInput).find(|node| node.is_focused()).expect("the name box takes the keys");
    focused.type_text("Tầng 2");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(*fake.renamed.borrow(), [("c1".to_owned(), "Tầng 2".to_owned())]);
}

#[test]
fn delete_asks_first() {
    let fake = online();
    let mut h = chat_history(&fake);
    let confirm = "Xoá chat này? Không hoàn tác được.";
    h.get_by_label("Nhà phố").click_secondary();
    h.run_steps(2);
    h.get_by_label("Xoá").click();
    h.run_steps(2);
    assert!(h.query_by_label(confirm).is_some());
    h.get_by_label("Thôi").click();
    h.run_steps(2);
    assert!(fake.deleted.borrow().is_empty());
    assert!(h.query_by_label(confirm).is_none());
    h.get_by_label("Nhà phố").click_secondary();
    h.run_steps(2);
    h.get_by_label("Xoá").click();
    h.run_steps(2);
    h.get_by_label("Xoá").click();
    h.run_steps(2);
    assert_eq!(*fake.deleted.borrow(), ["c1"]);
}

#[test]
fn the_banner_cancels_the_users_command() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    assert!(app.cmdline("line").is_none());
    crate::picore::waiting(&mut app, "LINE");
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("Kiến trúc đang chờ bạn xong lệnh LINE. Làm xong lệnh hoặc nhấn Esc để Kiến trúc vẽ tiếp.").is_some());
    h.get_by_label("Huỷ lệnh của tôi").click();
    h.run_steps(2);
    assert!(!h.state().session.prompting());
    assert!(h.query_by_label("Huỷ lệnh của tôi").is_none(), "the banner goes with the command");
}

#[test]
fn the_header_names_the_drawing_in_view() {
    let fake = online();
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Chưa mở bản vẽ nào").is_some());
    h.state_mut().session.new_drawing(true);
    h.run_steps(2);
    let title = active_title(h.state());
    assert!(h.query_by_label(&format!("Bản vẽ: {title}")).is_some());
    assert!(h.query_by_label("Chưa mở bản vẽ nào").is_none());
}

#[test]
fn the_list_puts_this_drawings_chats_first_and_shows_each_rows_drawing() {
    let fake = online();
    *fake.chats.borrow_mut() = vec![
        ChatSummary { id: "c1".into(), title: "Nhà phố".into(), drawing_title: Some("Nhà B.dwg".into()), ..ChatSummary::default() },
        ChatSummary {
            id: "c2".into(),
            title: "Biệt thự".into(),
            this_drawing: true,
            drawing_title: Some("Nhà A.dwg".into()),
            ..ChatSummary::default()
        },
    ];
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_label("Lịch sử chat").click();
    h.run_steps(2);
    let top = |label: &str| h.get_by_label(label).rect().top();
    let order = [top("Bản vẽ này"), top("Biệt thự"), top("Nhà A.dwg"), top("Bản vẽ khác"), top("Nhà phố"), top("Nhà B.dwg")];
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
}

#[test]
fn an_old_chat_has_no_input_and_shows_the_notice() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::User("Vẽ trục".into())];
        chat.read_only = Some(ReadOnly::OldChat);
    }
    let h = harness(app_with_drawing(&fake), 400.0);
    assert!(h.query_by_label("Chat này tạo ở phiên bản cũ. Mở chat mới để tiếp tục.").is_some());
    assert!(h.query_by_role(Role::MultilineTextInput).is_none());
    assert!(h.query_by_label("Gửi").is_none());
    assert!(h.query_by_label("Vẽ trục").is_some(), "its messages still show");
}

#[test]
fn a_chat_of_another_drawing_has_no_input_and_names_its_drawing() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.read_only = Some(ReadOnly::OtherDrawing("Nhà B.dwg".into()));
    }
    let mut app = app_with_drawing(&fake);
    app.session.new_drawing(true);
    let shown = active_title(&app);
    let mut h = harness(app, 400.0);
    h.run_steps(2);
    assert!(h.query_by_label("Chat này thuộc bản vẽ «Nhà B.dwg». Mở bản vẽ đó để tiếp tục.").is_some());
    assert!(h.query_by_role(Role::MultilineTextInput).is_none());
    assert_eq!(active_title(h.state()), shown, "the panel never switches the tab");
}

#[test]
fn the_draft_text_stays_with_its_tab() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    app.session.new_drawing(true);
    let mut h = harness(app, 400.0);
    let type_in = |h: &mut Harness<'_, CadApp>, text: &str| {
        h.get_by_role(Role::MultilineTextInput).focus();
        h.run_steps(2);
        h.get_by_role(Role::MultilineTextInput).type_text(text);
        h.run_steps(1);
    };
    type_in(&mut h, "Vẽ trục");
    h.state_mut().session.active = 0;
    h.run_steps(2);
    assert_eq!(h.state().assistant.draft, "");
    type_in(&mut h, "Vẽ cột");
    h.state_mut().session.active = 1;
    h.run_steps(2);
    assert_eq!(h.state().assistant.draft, "Vẽ trục");
    h.state_mut().session.active = 0;
    h.run_steps(2);
    assert_eq!(h.state().assistant.draft, "Vẽ cột");
}

#[test]
fn a_waiting_message_shows_it_waits() {
    let fake = online();
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = vec![ChatMessage::User("Vẽ trục".into())];
        chat.running = true;
        chat.waiting = vec!["Thêm cột".into()];
    }
    let h = harness(app_with_drawing(&fake), 400.0);
    let message = h.get_by_label("Thêm cột").rect();
    let note = h.get_by_label("Đang chờ lượt trước xong").rect();
    assert!(note.top() >= message.bottom(), "under the message: {message:?} {note:?}");
}

#[test]
fn a_marks_only_card_shows_on_its_own_tab_only() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    let uid = app.session.state().unwrap().uid;
    app.ai_turn_mut(uid, "s1").marks = two_marks();
    app.session.new_drawing(true);
    let mut h = harness(app, 400.0);
    assert!(h.query_by_label("AI đánh dấu ở Drawing1").is_none());
    h.state_mut().session.active = 0;
    h.run_steps(2);
    assert!(h.query_by_label("AI đánh dấu ở Drawing1").is_some());
}

#[test]
fn a_running_chat_and_an_unread_answer_badge_their_tabs() {
    let fake = online();
    let mut app = app_with_drawing(&fake);
    app.session.new_drawing(true);
    let uids: Vec<u64> = app.session.docs.iter().map(|doc| doc.uid).collect();
    *fake.tab_chats.borrow_mut() = vec![(uids[0], TabChat::Running), (uids[1], TabChat::Unread)];
    let mut h = Harness::builder().with_size(vec2(1366.0, 60.0)).build_ui_state(|ui, app: &mut CadApp| crate::chrome::file_tabs(app, ui), app);
    h.run_steps(2);
    let running = h.get_by_label("Trợ lý đang làm việc ở bản vẽ này").rect();
    let unread = h.get_by_label("Trợ lý đã trả lời").rect();
    assert!(h.get_by_label("Drawing1").rect().contains(running.center()), "{running:?}");
    assert!(h.get_by_label("Drawing2").rect().contains(unread.center()), "{unread:?}");
    fake.tab_chats.borrow_mut().clear();
    h.run_steps(2);
    assert!(h.query_by_label("Trợ lý đang làm việc ở bản vẽ này").is_none());
    assert!(h.query_by_label("Trợ lý đã trả lời").is_none());
}

fn check_row(verdict: Verdict, requirement: &str) -> CheckRow {
    CheckRow { verdict, requirement: requirement.into(), evidence: format!("Bằng chứng: {requirement}"), at: None }
}

fn check_report(id: &str, status: CheckStatus, stale: bool, rows: Vec<CheckRow>) -> CheckReport {
    CheckReport { id: id.into(), status, stale, rows, fix_sent: false }
}

/// Drafter chat `c1` holds `messages`; its switch is on.
fn drafter_chat(fake: &Rc<Fake>, messages: Vec<ChatMessage>) {
    if let Some(chat) = fake.current.borrow_mut().as_mut() {
        chat.messages = messages;
        chat.auto_check = Some(true);
    }
}

/// A panel tall enough that a long report is laid out whole.
fn tall(app: CadApp) -> Harness<'static, CadApp> {
    let mut h = Harness::builder().with_size(vec2(400.0, 2400.0)).build_ui_state(|ui, app: &mut CadApp| body(app, ui), app);
    h.run_steps(3);
    h
}

fn write(tool: &str, refusal: Option<&str>) -> LedgerWrite {
    LedgerWrite { tool: tool.into(), ok: refusal.is_none(), refusal: refusal.map(str::to_owned) }
}

#[test]
fn the_ledger_card_shows_the_turn_record() {
    let mut refused: Vec<LedgerWrite> = (1..=6).map(|n| write("cad_apply", Some(&format!("ops[{n}] (raw): bị từ chối")))).collect();
    refused.insert(0, write("cad_apply", None));
    let drew = Ledger {
        writes: refused,
        checks: vec![
            LedgerCheck { status: LedgerCheckStatus::NotChecked, checked: 0, scope: "vùng vừa vẽ".into() },
            LedgerCheck { status: LedgerCheckStatus::Passed, checked: 12, scope: "rules: all; window: whole drawing".into() },
        ],
        wrote_after_last_check: true,
        independent: IndependentCheck::Started,
    };
    let talked = Ledger { writes: Vec::new(), checks: Vec::new(), wrote_after_last_check: false, independent: IndependentCheck::Skipped };
    let cases = [
        (
            drew,
            vec![
                "Lệnh sửa bản vẽ: 1 thành công, 6 bị từ chối",
                "– cad_apply: ops[1] (raw): bị từ chối",
                "– cad_apply: ops[5] (raw): bị từ chối",
                "– … và 1 lệnh khác",
                "Kiểm tra 1: KHÔNG KIỂM ĐƯỢC GÌ, 0 đối tượng, vùng vừa vẽ",
                "Kiểm tra 2: đạt, 12 đối tượng, rules: all; window: whole drawing",
                "Sửa sau lần kiểm cuối: có (chưa kiểm sau lần sửa cuối)",
                "Kiểm tra độc lập: đã bắt đầu",
            ],
            vec!["– cad_apply: ops[6] (raw): bị từ chối"],
        ),
        (
            talked,
            vec!["Lệnh sửa bản vẽ: không có", "Kiểm tra: không có", "Kiểm tra độc lập: không chạy vì lượt này không sửa bản vẽ"],
            vec!["Sửa sau lần kiểm cuối: không", "Sửa sau lần kiểm cuối: có (chưa kiểm sau lần sửa cuối)"],
        ),
    ];
    for (ledger, shown, absent) in cases {
        let fake = online();
        drafter_chat(&fake, vec![ChatMessage::Assistant("Đã vẽ.".into()), ChatMessage::Ledger(ledger)]);
        let h = harness(app_with(&fake), 400.0);
        assert!(h.query_by_label("Bản ghi lượt này (do hệ thống lập)").is_some());
        let answer = h.get_by_label("Đã vẽ.").rect();
        for line in shown {
            let row = h.query_by_label(line).unwrap_or_else(|| panic!("no line {line}")).rect();
            assert!(row.top() >= answer.bottom(), "{line} is after the answer");
        }
        for line in absent {
            assert!(h.query_by_label(line).is_none(), "{line}");
        }
    }
}

#[test]
fn every_unchecked_row_is_drawn() {
    use Verdict::{Fail, Pass, Unchecked};
    let verdicts = [Pass, Unchecked, Fail, Unchecked, Pass, Unchecked, Fail, Unchecked, Pass, Unchecked, Fail, Pass];
    let rows = verdicts.iter().enumerate().map(|(i, verdict)| check_row(*verdict, &format!("Yêu cầu {}", i + 1))).collect();
    let fake = online();
    drafter_chat(&fake, vec![ChatMessage::Check(check_report("k1", CheckStatus::Completed, false, rows))]);
    let h = tall(app_with(&fake));
    assert!(h.query_by_label("Kiểm tra độc lập").is_some());
    assert_eq!(h.query_all_by_label("CHƯA KIỂM ĐƯỢC").count(), 5);
    assert_eq!(h.query_all_by_label("KHÔNG ĐẠT").count(), 3);
    assert_eq!(h.query_all_by_label("ĐẠT").count(), 4);
    let mut above = f32::MIN;
    for n in 1..=12 {
        let requirement = format!("Yêu cầu {n}");
        let row = h.query_by_label(&requirement).unwrap_or_else(|| panic!("{requirement} is not shown")).rect();
        assert!(row.top() > above, "{requirement} keeps its place");
        above = row.top();
        assert!(h.query_by_label(&format!("Bằng chứng: {requirement}")).is_some(), "the evidence of {requirement}");
    }
    assert!(h.query_by_label("Tổng: 4 đạt, 3 không đạt, 5 chưa kiểm được.").is_some());
}

#[test]
fn a_stale_report_is_labelled() {
    let fake = online();
    let rows = vec![check_row(Verdict::Fail, "Cửa D1 rộng 900")];
    drafter_chat(&fake, vec![ChatMessage::Check(check_report("k1", CheckStatus::Completed, true, rows))]);
    let h = harness(app_with(&fake), 400.0);
    let stale = h.get_by_label("Bản vẽ đã thay đổi sau khi kiểm tra bắt đầu.").rect();
    let row = h.get_by_label("Cửa D1 rộng 900").rect();
    assert!(stale.bottom() <= row.top(), "above the rows: {stale:?} {row:?}");
    assert!(h.query_by_label("KHÔNG ĐẠT").is_some(), "its rows still show");
}

#[test]
fn a_failed_check_shows_no_verdict() {
    let fake = online();
    drafter_chat(&fake, vec![ChatMessage::Check(check_report("k1", CheckStatus::Failed, false, Vec::new()))]);
    let mut h = harness(app_with(&fake), 400.0);
    assert!(h.query_by_label("Kiểm tra độc lập không hoàn tất.").is_some());
    for verdict in ["ĐẠT", "KHÔNG ĐẠT", "CHƯA KIỂM ĐƯỢC", "Tổng: 0 đạt, 0 không đạt, 0 chưa kiểm được.", "Sửa các mục không đạt"]
    {
        assert!(h.query_by_label(verdict).is_none(), "{verdict}");
    }
    h.get_by_label("Kiểm tra lại").click();
    h.run_steps(2);
    assert_eq!(fake.check_runs.get(), 1);
}

#[test]
fn the_fix_button_exists_only_for_a_usable_report_with_a_failed_row() {
    let failed = || vec![check_row(Verdict::Fail, "Cửa D1 rộng 900"), check_row(Verdict::Pass, "Tường dày 200")];
    let passed = || vec![check_row(Verdict::Pass, "Tường dày 200"), check_row(Verdict::Unchecked, "Chiều cao cửa")];
    let sent = CheckReport { fix_sent: true, ..check_report("k1", CheckStatus::Completed, false, failed()) };
    let cases = [
        ("usable, failed row", vec![check_report("k1", CheckStatus::Completed, false, failed())], true),
        ("no failed row", vec![check_report("k1", CheckStatus::Completed, false, passed())], false),
        ("stale", vec![check_report("k1", CheckStatus::Completed, true, failed())], false),
        ("failed check", vec![check_report("k1", CheckStatus::Failed, false, Vec::new())], false),
        ("running", vec![check_report("k1", CheckStatus::Running, false, Vec::new())], false),
        ("already asked", vec![sent], false),
        (
            "an older report",
            vec![check_report("k1", CheckStatus::Completed, false, failed()), check_report("k2", CheckStatus::Completed, false, passed())],
            false,
        ),
    ];
    for (case, reports, shown) in cases {
        let fake = online();
        drafter_chat(&fake, reports.into_iter().map(ChatMessage::Check).collect());
        let h = harness(app_with(&fake), 400.0);
        assert_eq!(h.query_by_label("Sửa các mục không đạt").is_some(), shown, "{case}");
        assert_eq!(h.query_all_by_label("Kiểm tra lại").count(), 1, "{case}: under the latest report only");
        if case == "running" {
            assert!(h.query_by_label("Đang kiểm tra…").is_some());
            assert!(disabled(&h, "Kiểm tra lại"), "a running check is not started again");
        }
    }
}

#[test]
fn pressing_it_sends_the_fixed_sentence_once() {
    let fake = online();
    let rows = vec![check_row(Verdict::Fail, "Cửa D1 rộng 900")];
    drafter_chat(&fake, vec![ChatMessage::Check(check_report("k1", CheckStatus::Completed, false, rows))]);
    let mut h = harness(app_with(&fake), 400.0);
    assert_eq!(fake.fixes.get(), 0, "nothing is sent without a press");
    h.get_by_label("Sửa các mục không đạt").click();
    h.run_steps(5);
    assert_eq!(fake.fixes.get(), 1);
    assert!(fake.sent.borrow().is_empty(), "the host sends it, as the user's message");
    assert_eq!(super::check::FIX_FAILED, "Sửa các mục KHÔNG ĐẠT trong báo cáo kiểm tra độc lập.");
}

#[test]
fn the_switch_reads_and_sets_auto_check() {
    let fake = online();
    drafter_chat(&fake, Vec::new());
    let mut h = harness(app_with(&fake), 400.0);
    h.get_by_label("Tự kiểm tra sau mỗi lượt vẽ").click();
    h.run_steps(2);
    assert_eq!(*fake.auto_checks.borrow(), [false]);
    assert!(fake.sent.borrow().is_empty());
    let head = online();
    let h = harness(app_with(&head), 400.0);
    assert!(h.query_by_label("Tự kiểm tra sau mỗi lượt vẽ").is_none(), "a chat without checks has no switch");
}

/// Check `k1`'s two marks on tab `uid`, and its report in the open chat.
fn check_with_marks(fake: &Rc<Fake>, app: &mut CadApp, uid: u64) {
    app.ai_checks.insert(uid, crate::AiCheckMarks { check: "k1".into(), marks: two_marks() });
    let rows = vec![check_row(Verdict::Fail, "Cửa D1 rộng 900")];
    drafter_chat(fake, vec![ChatMessage::Check(check_report("k1", CheckStatus::Completed, false, rows))]);
}

#[test]
fn a_checks_marks_are_listed_under_its_report_and_not_in_the_turn_card() {
    let (fake, mut app, uid) = app_with_agent_drawing();
    check_with_marks(&fake, &mut app, uid);
    let mut h = harness(app, 400.0);
    let report = h.get_by_label("Kiểm tra độc lập").rect();
    let turn = h.get_by_label("AI đã vẽ ở Drawing2").rect();
    let row = h.get_by_label("2. Cửa D3 chạm tủ").rect();
    assert!(row.top() > report.bottom() && row.bottom() < turn.top(), "under its report: {report:?} {row:?} {turn:?}");
    assert!(h.query_by_label("Đánh dấu của AI").is_none(), "the turn card lists its own marks only");
    h.get_by_label("2. Cửa D3 chạm tủ").click();
    h.run_steps(3);
    assert_eq!(active_title(h.state()), "Drawing2", "a mark row goes to the check's tab");
    let (x, y) = view_center(h.state());
    assert!((x - 50.0).abs() < 1e-6 && (y - 25.0).abs() < 1e-6, "zoomed to the window: {x},{y}");
}

#[test]
fn keep_and_discard_leave_them_listed() {
    for button in ["Giữ", "Bỏ"] {
        let (fake, mut app, uid) = app_with_agent_drawing();
        check_with_marks(&fake, &mut app, uid);
        let mut h = harness(app, 400.0);
        h.get_by_label(button).click();
        h.run_steps(3);
        assert!(h.state().ai_turns.is_empty(), "{button} ends the turn's card");
        assert_eq!(h.state().ai_checks.get(&uid).map(|held| held.marks.len()), Some(2), "{button}");
        assert!(h.query_by_label("1. Chỗ hở tường trục B").is_some(), "{button}");
    }
}

#[test]
fn bo_danh_dau_removes_them() {
    let (fake, mut app, uid) = app_with_agent_drawing();
    check_with_marks(&fake, &mut app, uid);
    let mut h = harness(app, 400.0);
    h.get_by_label("Bỏ đánh dấu").click();
    h.run_steps(3);
    assert!(!h.state().ai_checks.contains_key(&uid));
    assert!(h.query_by_label("1. Chỗ hở tường trục B").is_none());
    assert!(h.query_by_label("Bỏ đánh dấu").is_none());
    assert_eq!(h.state().ai_turns.len(), 1, "the turn's card stays");
    assert!(h.query_by_label("Kiểm tra độc lập").is_some(), "the report stays");
}

// ---------- the message box's height ----------

const TALL: f32 = 640.0;
const GRIP: &str = "Kéo để đổi chiều cao ô nhập · nhấp đúp để tự giãn";

/// `n` lines in the message box in one go, the cursor after the last.
fn type_lines(h: &mut Harness<'_, CadApp>, n: usize) {
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    let text: Vec<String> = (1..=n).map(|i| format!("dòng {i} của yêu cầu")).collect();
    h.event(egui::Event::Paste(text.join("\n")));
    // The box scrolls to the cursor in an animation of up to a third of a second.
    h.run_steps(30);
}

fn grip(h: &Harness<'_, CadApp>) -> egui::Rect {
    h.get_by_label(GRIP).rect()
}

/// Six lines: the box grows to show every one, the whole input (box, Gửi, Đính kèm…) stays in the panel, and once sent the
/// box is two lines again.
#[test]
fn six_lines_grow_the_box_and_the_input_stays_in_the_panel() {
    let fake = online();
    let mut h = harness(app_with(&fake), 260.0);
    let empty = h.state().assistant.composer.shown;
    type_lines(&mut h, 6);
    assert_eq!(h.state().assistant.draft.lines().count(), 6);
    let grown = h.state().assistant.composer.shown;
    let editor = h.get_by_role(Role::MultilineTextInput).rect();
    assert!(grown > empty * 2.5, "the box grows with the lines: {empty} → {grown}");
    assert!((editor.height() - grown).abs() < 1.0, "every line shows, none scrolled away: {editor:?}, {grown}");
    let (send, attach) = (h.get_by_label("Gửi").rect(), h.get_by_label("Đính kèm…").rect());
    assert!(editor.bottom() <= send.top(), "the box is above Gửi: {editor:?} {send:?}");
    assert!(send.bottom() <= TALL && attach.bottom() <= TALL, "Gửi and Đính kèm… stay in the panel: {send:?} {attach:?}");
    assert!(send.right() <= 260.5 && editor.right() <= 260.5, "nothing wider than a narrow panel");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(fake.sent.borrow().len(), 1);
    assert!((h.state().assistant.composer.shown - empty).abs() < 0.5, "sent: two lines again");
}

/// Thirty lines: the box stops at its limit and scrolls inside with the line being typed in view; the chat above keeps its
/// room, and Gửi stays in the panel even with files attached.
#[test]
fn thirty_lines_scroll_inside_the_box_and_the_chat_keeps_its_room() {
    let fake = online();
    let mut h = harness(app_with(&fake), 320.0);
    type_lines(&mut h, 30);
    let shown = h.state().assistant.composer.shown;
    assert!(shown <= TALL * 0.4 + 0.5, "the box grows by itself to 40 % of the panel at most: {shown}");
    let editor = h.get_by_role(Role::MultilineTextInput).rect();
    let send = h.get_by_label("Gửi").rect();
    assert!(editor.height() > shown + 100.0, "the text is taller than the box: it scrolls inside");
    assert!(
        editor.bottom() <= send.top() && editor.bottom() > grip(&h).bottom(),
        "scrolled to the cursor, after the last line: {editor:?} {send:?} {:?}",
        grip(&h)
    );
    assert!(send.bottom() <= TALL, "Gửi stays in the panel: {send:?}");
    assert!(grip(&h).top() > TALL * 0.4, "the chat keeps its room: {:?}", grip(&h));

    for _ in 0..3 {
        attach_pdf(h.state_mut());
    }
    h.run_steps(3);
    let send = h.get_by_label("Gửi").rect();
    assert!(send.bottom() <= TALL, "with files too: {send:?}");
    assert!(h.get_by_label("Đính kèm…").rect().bottom() <= TALL);
    assert!(grip(&h).top() > TALL * 0.2, "the chat still shows: {:?}", grip(&h));
}

/// Dragged up, the grip makes the box taller (60 % of the panel at most); the height stays after a send; a double-click
/// makes the box fit the text again.
#[test]
fn the_grip_sets_the_height_and_a_double_click_fits_the_text_again() {
    let fake = online();
    // Steps of 1/60 s: the two clicks of a double-click land within its 0.3 s (each queued event is a step of its own).
    let mut h = Harness::builder()
        .with_size(vec2(320.0, TALL))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut CadApp| body(app, ui), app_with(&fake));
    h.run_steps(3);
    let auto = h.state().assistant.composer.shown;
    let drag = |h: &mut Harness<'_, CadApp>, dy: f32| {
        let at = grip(h).center();
        h.hover_at(at);
        h.run_steps(1);
        h.drag_at(at);
        h.run_steps(1);
        h.hover_at(at + vec2(0.0, dy));
        h.run_steps(2);
        h.drop_at(at + vec2(0.0, dy));
        h.run_steps(3);
    };
    drag(&mut h, -120.0);
    let set = h.state().assistant.composer.set_height.unwrap();
    assert!((set - (auto + 120.0)).abs() < 2.0, "dragged 120 up: {auto} → {set}");
    assert!((h.state().assistant.composer.shown - set).abs() < 0.5, "the box takes it");
    assert!(h.get_by_label("Gửi").rect().bottom() <= TALL);

    drag(&mut h, -1000.0);
    let set = h.state().assistant.composer.set_height.unwrap();
    assert!(set <= TALL * 0.6 + 0.5, "60 % of the panel at most: {set}");
    assert!(h.get_by_label("Gửi").rect().bottom() <= TALL);

    type_lines(&mut h, 2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(fake.sent.borrow().len(), 1);
    assert_eq!(h.state().assistant.composer.set_height, Some(set), "the user's height stays after a send");

    let grip_node = h.get_by_label(GRIP);
    grip_node.click();
    grip_node.click();
    h.run_steps(3);
    assert_eq!(h.state().assistant.composer.set_height, None, "double-clicked: the box fits the text again");
    assert!((h.state().assistant.composer.shown - auto).abs() < 0.5);
}
