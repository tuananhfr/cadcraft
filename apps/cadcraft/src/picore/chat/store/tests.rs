use std::collections::HashMap;

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatMessage, TabChat, UploadStatus};

use super::super::frames::Incoming;
use super::{Store, TabRef};

/// Online, with agent `a1` chosen and the start-up requests taken.
fn online() -> Store {
    let mut store = Store::new(true);
    store.connected();
    store.on_frame(Incoming::Res { id: "c2".into(), outcome: Ok(json!({"agents": [{"id": "a1", "name": "Kiến trúc"}], "defaultId": "a1"})) });
    store.take_outbox();
    store
}

fn runs(store: &mut Store) -> Vec<Value> {
    store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).filter(|frame| frame["method"] == "agent.run").collect()
}

fn pointing() -> Value {
    json!({"drawing": {"id": "7", "title": "Tầng 1"}, "units": "mm", "view": null, "items": [{"kind": "point", "at": [1, 2]}]})
}

#[test]
fn cad_task_card_loads_from_history_and_rejects_a_late_response() {
    fn request(store: &mut Store, method: &str) -> Value {
        store.take_outbox().iter().map(|s| serde_json::from_str::<Value>(s).unwrap()).find(|v| v["method"] == method).unwrap()
    }
    let mut store = online();
    store.open_chat(Some("s1"));
    let req = request(&mut store, "sessions.history");
    reply(
        &mut store,
        &req,
        json!({"sessionKey":"web:u:s1","approvals":[],"messages":[
            {"role":"assistant","content":[{"type":"toolCall","id":"call","name":"assign_task"}]},
            {"role":"toolResult","toolName":"assign_task","toolCallId":"call","isError":false},
            {"role":"assistant","content":[{"type":"text","text":"Đã tạo phiếu"}]}
        ]}),
    );
    let list = request(&mut store, "sessions.cadTasks");
    assert_eq!(list["params"], json!({"sessionId":"s1","action":"list","form":3}));
    let card = json!({"id":"t","revision":1,"state":"NEW"});
    reply(&mut store, &list, json!({"tasks":[card]}));
    assert_eq!(store.task_cards(), (vec![card], false));
    store.task_action(json!({"action":"list"}));
    let refresh = request(&mut store, "sessions.cadTasks");
    store.open_chat(Some("s2"));
    reply(&mut store, &refresh, json!({"tasks":[{"id":"t"}]}));
    assert!(store.task_cards().0.is_empty());
}

#[test]
fn send_adds_cad_pointing() {
    let mut store = online();
    store.open_chat(Some("s1"));
    store.take_outbox();
    store.send("Sửa chỗ này", "k1".into(), Some(pointing()), &[]);
    let sent = runs(&mut store);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["params"]["cadPointing"], pointing());
    assert_eq!(sent[0]["params"]["text"], "Sửa chỗ này");
}

#[test]
fn send_without_pointing_has_no_key() {
    let mut store = online();
    store.send("Chào", "k1".into(), None, &[]);
    let sent = runs(&mut store);
    assert_eq!(sent.len(), 1);
    assert!(sent[0]["params"].get("cadPointing").is_none(), "{}", sent[0]);
}

#[test]
fn queued_message_keeps_its_pointing() {
    let mut store = online();
    store.send("Vẽ trục", "k1".into(), None, &[]);
    let first = runs(&mut store);
    let id = first[0]["id"].as_str().unwrap().to_owned();
    store.send("Sửa chỗ này", "k2".into(), Some(pointing()), &[]);
    assert!(runs(&mut store).is_empty(), "it waits for the new chat's id");
    store.on_frame(Incoming::Res { id, outcome: Ok(json!({"runId": "r1", "sessionId": "s1"})) });
    assert!(runs(&mut store).is_empty(), "and for the first run's end");
    end_run(&mut store, "r1", &["Vẽ trục"], "Xong.");
    let queued = runs(&mut store);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0]["params"]["sessionId"], "s1");
    assert_eq!(queued[0]["params"]["cadPointing"], pointing());
}

fn event(payload: Value) -> Incoming {
    Incoming::Event { name: payload["type"].as_str().unwrap().to_owned(), payload }
}

/// Answers request `request` with `payload`.
fn reply(store: &mut Store, request: &Value, payload: Value) {
    store.on_frame(Incoming::Res { id: request["id"].as_str().unwrap().to_owned(), outcome: Ok(payload) });
}

/// `run.end` of `run_id` with the answer `text`, then the history read after it: `users`, the
/// user messages so far, and that answer.
fn end_run(store: &mut Store, run_id: &str, users: &[&str], text: &str) {
    store.on_frame(event(json!({"type": "run.end", "runId": run_id, "status": "completed", "text": text})));
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert!(!asked.iter().any(|frame| frame["method"] == "agent.run"), "nothing is posted before the history: {asked:?}");
    let history = asked.iter().find(|frame| frame["method"] == "sessions.history").expect("the history is read after the run");
    let mut messages: Vec<Value> = users.iter().map(|text| json!({"role": "user", "content": text, "attachments": []})).collect();
    messages.push(json!({"role": "assistant", "content": [{"type": "text", "text": text}]}));
    reply(store, history, json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": messages}));
}

fn shown(store: &Store) -> Vec<ChatMessage> {
    store.current(&HashMap::new()).map(|chat| chat.messages).unwrap_or_default()
}

fn waiting(store: &Store) -> Vec<String> {
    store.current(&HashMap::new()).map(|chat| chat.waiting).unwrap_or_default()
}

fn tab(uid: u64) -> TabRef {
    TabRef { uid, key: format!("{uid:032x}"), path_hash: None, title: format!("Tầng {uid}") }
}

/// Tab `uid` in view, message `text` sent from it and pi-core's answer: run `r{uid}` of chat `s{uid}`.
fn running_on(store: &mut Store, uid: u64, text: &str) {
    store.set_view(Some(tab(uid)));
    store.send(text, format!("k-{text}"), None, &[]);
    let run = runs(store).remove(0);
    reply(store, &run, json!({"runId": format!("r{uid}"), "sessionId": format!("s{uid}")}));
}

#[test]
fn each_tab_has_its_own_conversation() {
    let mut store = online();
    store.set_view(Some(tab(1)));
    store.send("Vẽ trục", "k1".into(), None, &[]);
    store.set_view(Some(tab(2)));
    assert!(shown(&store).is_empty());
    assert_eq!(store.open_id(), None);
    store.set_view(Some(tab(1)));
    assert_eq!(shown(&store), [ChatMessage::User("Vẽ trục".into())]);
}

#[test]
fn switching_tabs_during_a_run_keeps_the_run() {
    let mut store = online();
    running_on(&mut store, 1, "Vẽ trục");
    assert_eq!(store.tab_chats(), [(1, TabChat::Running)]);
    store.set_view(Some(tab(2)));
    store.take_outbox();
    store.on_frame(event(json!({"type": "text.delta", "runId": "r1", "delta": "Đã vẽ"})));
    end_run(&mut store, "r1", &["Vẽ trục"], "Đã vẽ trục.");
    assert_eq!(store.tab_chats(), [(1, TabChat::Unread)]);
    assert!(shown(&store).is_empty(), "tab 2's conversation is untouched");
    store.set_view(Some(tab(1)));
    assert_eq!(shown(&store), [ChatMessage::User("Vẽ trục".into()), ChatMessage::Assistant("Đã vẽ trục.".into())]);
    assert!(store.tab_chats().is_empty(), "seen once its tab is in view");
}

#[test]
fn a_message_from_tab_2_while_tab_1_runs_is_its_own_run() {
    let mut store = online();
    running_on(&mut store, 1, "Vẽ trục");
    store.set_view(Some(tab(2)));
    store.send("Vẽ cột", "k2".into(), None, &[]);
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    let runs: Vec<&Value> = asked.iter().filter(|frame| frame["method"] == "agent.run").collect();
    assert_eq!(runs.len(), 1, "{asked:?}");
    assert_eq!(runs[0]["params"]["cadTab"]["id"], "2");
    assert!(runs[0]["params"].get("sessionId").is_none(), "a new chat of its own: {}", runs[0]);
    assert!(!asked.iter().any(|frame| frame["method"] == "agent.abort"), "tab 1's run is not stopped");
    assert_eq!(store.tab_chats(), [(1, TabChat::Running), (2, TabChat::Running)]);
}

#[test]
fn the_run_request_names_the_tab_it_was_sent_from() {
    let mut store = online();
    store.set_view(Some(tab(7)));
    store.send("Vẽ trục", "k1".into(), None, &[]);
    let sent = runs(&mut store);
    assert_eq!(sent[0]["params"]["cadTab"], json!({"id": "7", "key": format!("{:032x}", 7), "title": "Tầng 7"}));
    let mut saved_before_its_key = tab(8);
    saved_before_its_key.path_hash = Some("c".repeat(32));
    store.set_view(Some(saved_before_its_key));
    store.send("Vẽ cột", "k2".into(), None, &[]);
    assert_eq!(runs(&mut store)[0]["params"]["cadTab"]["pathHash"], "c".repeat(32));
}

#[test]
fn a_message_during_a_run_waits_for_the_runs_end() {
    let mut store = online();
    running_on(&mut store, 1, "Vẽ trục");
    store.send("Thêm cột", "k2".into(), None, &[]);
    assert!(runs(&mut store).is_empty(), "one run at a time");
    assert_eq!(waiting(&store), ["Thêm cột"]);
    assert_eq!(shown(&store), [ChatMessage::User("Vẽ trục".into())]);
    end_run(&mut store, "r1", &["Vẽ trục"], "Đã vẽ trục.");
    let posted = runs(&mut store);
    assert_eq!(posted.len(), 1);
    assert_eq!((posted[0]["params"]["text"].as_str(), posted[0]["params"]["sessionId"].as_str()), (Some("Thêm cột"), Some("s1")));
    assert!(waiting(&store).is_empty());
    assert_eq!(
        shown(&store),
        [ChatMessage::User("Vẽ trục".into()), ChatMessage::Assistant("Đã vẽ trục.".into()), ChatMessage::User("Thêm cột".into())],
        "the first answer comes before it"
    );
}

#[test]
fn stop_drops_the_waiting_messages() {
    let mut store = online();
    running_on(&mut store, 1, "Vẽ trục");
    store.send("Thêm cột", "k2".into(), None, &[]);
    store.stop();
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert_eq!(asked.iter().filter(|frame| frame["method"] == "agent.abort").count(), 1, "{asked:?}");
    assert!(waiting(&store).is_empty());
    end_run(&mut store, "r1", &["Vẽ trục"], "Đã dừng.");
    assert!(runs(&mut store).is_empty(), "nothing waited");
}

#[test]
fn closing_a_tab_forgets_its_conversation() {
    let mut store = online();
    running_on(&mut store, 1, "Vẽ trục");
    store.set_view(Some(tab(2)));
    store.take_outbox();
    store.close_tab(1);
    assert!(store.take_outbox().is_empty(), "nothing is sent to pi-core");
    assert!(store.tab_chats().is_empty());
    store.on_frame(event(json!({"type": "text.delta", "runId": "r1", "delta": "Đã vẽ"})));
    store.set_view(Some(tab(1)));
    assert!(shown(&store).is_empty());
    assert_eq!(store.open_id(), None);
}

#[test]
fn a_delegated_task_keeps_its_last_50_steps() {
    let mut store = online();
    store.send("Giao việc", "k1".into(), None, &[]);
    let id = runs(&mut store)[0]["id"].as_str().unwrap().to_owned();
    store.on_frame(Incoming::Res { id, outcome: Ok(json!({"runId": "r1", "sessionId": "s1"})) });
    let event = |payload: Value| Incoming::Event { name: payload["type"].as_str().unwrap().to_owned(), payload };
    store.on_frame(event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "t1", "toolName": "delegate"})));
    for n in 0..60 {
        let step =
            json!({"type": "delegate.event", "runId": "r1", "toolCallId": "t1", "index": 0, "toolName": format!("tool{n}"), "status": "running"});
        store.on_frame(event(step));
    }
    let Some(ChatMessage::Delegate(card)) = store.current(&HashMap::new()).unwrap().messages.pop() else { panic!("no card") };
    let steps = &card.tasks[0].steps;
    assert_eq!(steps.len(), 50);
    assert_eq!((steps[0].0.as_str(), steps[49].0.as_str()), ("tool10", "tool59"), "the oldest go");
}

/// The methods of the requests waiting to be sent.
fn asked_methods(store: &mut Store) -> Vec<String> {
    store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()["method"].as_str().unwrap_or_default().to_owned()).collect()
}

#[test]
fn opening_the_panel_asks_the_agents_again_once_a_minute() {
    let mut store = online();
    let now = std::time::Instant::now();
    store.reload_agents(now);
    assert!(asked_methods(&mut store).is_empty(), "the list from the connection is still fresh");
    let later = now + std::time::Duration::from_secs(61);
    store.reload_agents(later);
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert_eq!(asked.iter().map(|frame| frame["method"].as_str().unwrap()).collect::<Vec<_>>(), ["agents.cad"]);
    store.reload_agents(later + std::time::Duration::from_secs(120));
    assert!(asked_methods(&mut store).is_empty(), "not while the last ask is unanswered");
    let id = asked[0]["id"].as_str().unwrap().to_owned();
    store.on_frame(Incoming::Res { id, outcome: Ok(json!({"agents": [{"id": "a1", "name": "PI CAD mới"}], "defaultId": "a1"})) });
    assert_eq!(store.agents().agents[0].name, "PI CAD mới", "the new name replaces the old");
    assert_eq!(store.agents().selected.as_deref(), Some("a1"));
    store.reload_agents(later + std::time::Duration::from_secs(30));
    assert!(asked_methods(&mut store).is_empty(), "fresh again");
}

#[test]
fn the_agents_are_not_asked_again_offline() {
    let mut store = online();
    store.lost();
    store.reload_agents(std::time::Instant::now() + std::time::Duration::from_secs(600));
    assert!(asked_methods(&mut store).is_empty());
}

fn frames_of(store: &mut Store, method: &str) -> Vec<Value> {
    store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).filter(|frame| frame["method"] == method).collect()
}

/// Opens chat `s1`, whose history shows the files `(id, name, size)` as attachments.
fn chat_with_files(store: &mut Store, files: &[(&str, &str, u64)]) {
    store.open_chat(Some("s1"));
    let attachments: Vec<Value> =
        files.iter().map(|(id, name, size)| json!({"id": id, "name": name, "mime": "application/acad", "size": size})).collect();
    let history = frames_of(store, "sessions.history").pop().expect("the history is read");
    reply(
        store,
        &history,
        json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": [{"role": "user", "content": "Gửi tệp", "attachments": attachments}]}),
    );
    if let Some(attach) = frames_of(store, "sessions.attach").pop() {
        reply(store, &attach, json!({"active": null}));
    }
}

#[test]
fn a_result_file_over_50_mib_comes_down_by_its_link_and_is_checked_on_use() {
    use cadcraft_ui_egui::assistant::{FileFetch, corrupt_file_text};
    let mut store = online();
    let size = 80 << 20;
    chat_with_files(&mut store, &[("big", "mo-hinh.dwg", size)]);
    assert_eq!(store.file("big"), FileFetch::Pending);
    let read = frames_of(&mut store, "files.read").pop().expect("files.read");
    let refused = super::super::frames::Failure {
        code: "SIZE_LIMIT".into(),
        message: "File is larger than 50 MiB".into(),
        url: Some("/api/files/big/signed?sig=x".into()),
    };
    store.on_frame(Incoming::Res { id: read["id"].as_str().unwrap().to_owned(), outcome: Err(refused) });
    assert_eq!(store.file("big"), FileFetch::Downloading { done: 0, total: size });
    let large = store.take_large();
    assert_eq!(large.len(), 1);
    assert_eq!(
        (large[0].id.as_str(), large[0].url.as_str(), large[0].size, large[0].name.as_str()),
        ("big", "/api/files/big/signed?sig=x", size, "mo-hinh.dwg")
    );
    assert!(frames_of(&mut store, "files.read").is_empty(), "asked once");

    let dir = std::env::temp_dir().join(format!("ubotcad-store-large-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mo-hinh.dwg");
    std::fs::write(&path, b"AC1032").unwrap();
    store.large_finished("big", Ok((path.clone(), "application/acad".into(), "cd".repeat(32))));
    assert_eq!(store.checked_bytes("big"), Some((6, "cd".repeat(32))));
    assert_eq!(store.file("big"), FileFetch::OnDisk(path.clone(), "application/acad".into()));
    assert_eq!(store.checked_on_disk("big"), Some(path.clone()));
    store.large_finished("big", Err("late".into()));
    assert_eq!(store.file("big"), FileFetch::OnDisk(path.clone(), "application/acad".into()), "a finished file stays");

    // Changed on disk since it was checked: not used, and fetched again after "Thử lại".
    std::fs::write(&path, b"AC1032 changed").unwrap();
    assert_eq!(store.checked_on_disk("big"), None);
    assert_eq!(store.file("big"), FileFetch::Failed(corrupt_file_text()));
    store.retry_file("big");
    assert_eq!(store.file("big"), FileFetch::Pending);
    assert_eq!(frames_of(&mut store, "files.read").len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_large_file_without_an_announced_size_is_not_downloaded() {
    use cadcraft_ui_egui::assistant::FileFetch;
    let mut store = online();
    assert_eq!(store.file("x"), FileFetch::Pending);
    let read = frames_of(&mut store, "files.read").pop().unwrap();
    let refused = super::super::frames::Failure { code: "SIZE_LIMIT".into(), message: String::new(), url: Some("/api/files/x/signed".into()) };
    store.on_frame(Incoming::Res { id: read["id"].as_str().unwrap().to_owned(), outcome: Err(refused) });
    assert!(matches!(store.file("x"), FileFetch::Failed(_)));
    assert!(store.take_large().is_empty());
}

#[test]
fn a_checked_file_is_not_fetched_again_when_the_history_or_the_connection_comes_back() {
    use cadcraft_ui_egui::assistant::{FileFetch, corrupt_file_text};
    let mut store = online();
    chat_with_files(&mut store, &[("f1", "a.dwg", 3), ("f2", "b.dwg", 3)]);
    store.file("f1");
    store.file("f2");
    let reads = frames_of(&mut store, "files.read");
    assert_eq!(reads.len(), 2);
    reply(&mut store, &reads[0], json!({"name": "a.dwg", "mime": "application/acad", "size": 3, "data": "AQID"}));
    reply(&mut store, &reads[1], json!({"name": "b.dwg", "mime": "application/acad", "size": 4, "data": "AQID"}));
    assert_eq!(store.file("f1"), FileFetch::Ready(vec![1u8, 2, 3].into(), "application/acad".into()));
    assert_eq!(store.file("f2"), FileFetch::Failed(corrupt_file_text()), "the size pi-core announced is checked");
    chat_with_files(&mut store, &[("f1", "a.dwg", 3), ("f2", "b.dwg", 3)]);
    store.connected();
    store.take_outbox();
    assert_eq!(store.file("f1"), FileFetch::Ready(vec![1u8, 2, 3].into(), "application/acad".into()));
    assert!(frames_of(&mut store, "files.read").is_empty(), "a checked file is kept for the session");
    store.retry_file("f1");
    assert!(frames_of(&mut store, "files.read").is_empty(), "only a failure is retried");
}

fn refuse(store: &mut Store, request: &Value, code: &str, message: &str) {
    let failure = super::super::frames::Failure { code: code.into(), message: message.into(), url: None };
    store.on_frame(Incoming::Res { id: request["id"].as_str().unwrap().to_owned(), outcome: Err(failure) });
}

/// Chat `s1` open on tab 3, its history (with no `assign_task`) read and its quiet task list answered empty.
fn task_form_chat() -> Store {
    let mut store = online();
    store.set_view(Some(tab(3)));
    store.open_chat(Some("s1"));
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(&mut store, &history, json!({"sessionKey": "web:u:s1", "approvals": [], "messages": []}));
    let list = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert_eq!(list["params"], json!({"sessionId": "s1", "action": "list", "form": 3}));
    reply(&mut store, &list, json!({"tasks": []}));
    store
}

#[test]
fn the_task_form_asks_for_the_catalog_of_the_chat_in_view() {
    let mut store = task_form_chat();
    store.load_task_catalog();
    let asked = frames_of(&mut store, "sessions.cadTasks");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0]["params"],
        json!({"sessionId": "s1", "action": "catalog", "form": 3, "cadTab": {"id": "3", "key": format!("{:032x}", 3), "title": "Tầng 3"}})
    );
    assert_eq!(store.task_catalog(), (None, true, None));
    store.load_task_catalog();
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty(), "one catalog request at a time");
    let template = json!({"id": "TSK-0179", "title": "Kiểm tra", "output": "Báo cáo", "criteria": "",
        "fields": [{"key": "pih_0179_1", "label": "Bản vẽ", "fixed": true, "value": "Tầng 3"}]});
    reply(&mut store, &asked[0], json!({"catalog": [template.clone()]}));
    assert_eq!(store.task_catalog(), (Some(vec![template]), false, None));
}

#[test]
fn an_old_pi_core_without_the_catalog_says_so_in_the_form() {
    let mut store = task_form_chat();
    store.load_task_catalog();
    let asked = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &asked, "not_found", "Session not found");
    assert_eq!(store.task_catalog(), (None, false, Some(super::TASK_FORM_UNSUPPORTED.to_owned())));
    assert_eq!(store.current(&HashMap::new()).unwrap().error, None, "nothing in the chat itself");
}

#[test]
fn create_sends_the_template_values_session_and_tab_and_its_answer_shows_the_card() {
    let mut store = task_form_chat();
    store.create_task("TSK-0120", " Kiểm tra tầng 3 ", json!({"pih_0120_1": "Tầng 3"}));
    let asked = frames_of(&mut store, "sessions.cadTasks");
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0]["params"],
        json!({"sessionId": "s1", "action": "create", "form": 3, "catalogId": "TSK-0120", "request": "Kiểm tra tầng 3",
            "values": {"pih_0120_1": "Tầng 3"}, "cadTab": {"id": "3", "key": format!("{:032x}", 3), "title": "Tầng 3"}})
    );
    assert!(store.task_catalog().1, "the form waits");
    assert!(store.task_cards().1, "the cards wait too");
    store.task_action(json!({"action": "list"}));
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty(), "no card action meanwhile");
    let card = json!({"id": "t1", "revision": 1, "state": "NEW", "title": "TSK-0120 · Kiểm tra"});
    reply(&mut store, &asked[0], json!({"tasks": [card.clone()]}));
    assert_eq!(store.task_cards(), (vec![card], false));
    assert_eq!(store.task_catalog(), (None, false, None));
}

#[test]
fn a_refused_create_keeps_the_catalog_and_shows_why() {
    let mut store = task_form_chat();
    store.load_task_catalog();
    let catalog = frames_of(&mut store, "sessions.cadTasks").remove(0);
    reply(&mut store, &catalog, json!({"catalog": [{"id": "TSK-0120", "title": "Kiểm tra", "fields": []}]}));
    store.create_task("TSK-0120", "", json!({}));
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &create, "bad_request", "Hãy mở đúng bản vẽ của phiếu.");
    let (kept, loading, error) = store.task_catalog();
    assert_eq!(kept.map(|catalog| catalog.len()), Some(1));
    assert!(!loading);
    assert_eq!(error.as_deref(), Some("Hãy mở đúng bản vẽ của phiếu."));
    assert!(store.task_cards().0.is_empty());
}

/// A new chat on tab 1, nothing asked yet.
fn new_task_form_chat() -> Store {
    let mut store = online();
    store.set_view(Some(tab(1)));
    store.open_chat(None);
    store.take_outbox();
    store
}

#[test]
fn a_new_chat_asks_for_the_catalog_without_a_session() {
    let mut store = new_task_form_chat();
    store.load_task_catalog();
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert_eq!(asked.len(), 1, "no message is sent for the user: {asked:?}");
    assert_eq!(asked[0]["method"], "sessions.cadTasks");
    assert_eq!(asked[0]["params"], json!({"action": "catalog", "form": 3, "cadTab": {"id": "1", "key": format!("{:032x}", 1), "title": "Tầng 1"}}));
    let template = json!({"id": "TSK-0120", "title": "Kiểm tra", "fields": []});
    reply(&mut store, &asked[0], json!({"catalog": [template.clone()]}));
    assert_eq!(store.task_catalog(), (Some(vec![template]), false, None));
}

#[test]
fn create_in_a_new_chat_opens_it_as_its_first_run_would_and_the_next_message_goes_there() {
    let mut store = new_task_form_chat();
    store.create_task("TSK-0120", " Kiểm tra ", json!({"pih_0120_1": "Tầng 1"}));
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    let cad_tab = json!({"id": "1", "key": format!("{:032x}", 1), "title": "Tầng 1"});
    assert_eq!(
        create["params"],
        json!({"action": "create", "form": 3, "catalogId": "TSK-0120", "request": "Kiểm tra", "values": {"pih_0120_1": "Tầng 1"},
            "cadTab": cad_tab, "newChat": {"agentId": "a1", "cadTab": cad_tab}})
    );
    // `newChat` is what the first message of such a chat would have sent, without the message.
    let mut first = online();
    first.set_view(Some(tab(1)));
    first.send("Vẽ trục", "k0".into(), None, &[]);
    let mut run = runs(&mut first).remove(0)["params"].clone();
    for key in ["text", "idempotencyKey"] {
        run.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(create["params"]["newChat"], run);

    store.send("Vẽ trục", "k1".into(), None, &[]);
    assert!(runs(&mut store).is_empty(), "the message waits for the chat the task opens");
    assert_eq!(waiting(&store), ["Vẽ trục"]);
    let card = json!({"id": "t1", "revision": 1, "state": "CLARIFY", "title": "TSK-0120 · Kiểm tra"});
    reply(&mut store, &create, json!({"sessionId": "s9", "tasks": [card.clone()]}));
    assert_eq!(store.open_id(), Some("s9"), "the chat in view is the one pi-core opened");
    assert_eq!(store.task_cards(), (vec![card], false));
    assert_eq!(store.task_catalog().2, None);
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert!(asked.iter().any(|frame| frame["method"] == "sessions.list"), "the chat list shows it: {asked:?}");
    let posted: Vec<&Value> = asked.iter().filter(|frame| frame["method"] == "agent.run").collect();
    assert_eq!(posted.len(), 1);
    assert_eq!((posted[0]["params"]["sessionId"].as_str(), posted[0]["params"]["text"].as_str()), (Some("s9"), Some("Vẽ trục")));
    assert!(posted[0]["params"].get("projectId").is_none());
    reply(&mut store, posted[0], json!({"runId": "r9", "sessionId": "s9"}));
    assert_eq!(store.open_id(), Some("s9"));
}

#[test]
fn a_refused_create_in_a_new_chat_keeps_it_new() {
    let mut store = new_task_form_chat();
    store.create_task("TSK-0120", "", json!({}));
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &create, "bad_request", "Hãy mở đúng bản vẽ của phiếu.");
    assert_eq!(store.open_id(), None);
    assert_eq!(store.task_catalog().2.as_deref(), Some("Hãy mở đúng bản vẽ của phiếu."));
    store.send("Vẽ trục", "k1".into(), None, &[]);
    let run = runs(&mut store).remove(0);
    assert!(run["params"].get("sessionId").is_none(), "its first message opens it");
    // A pi-core that takes the form only in an opened chat.
    let mut store = new_task_form_chat();
    store.create_task("TSK-0120", "", json!({}));
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &create, "bad_request", "sessionId must be a non-empty string");
    assert_eq!(store.task_catalog().2.as_deref(), Some(super::TASK_FORM_UNSUPPORTED));
}

#[test]
fn a_new_chat_whose_first_message_is_on_its_way_takes_no_task_yet() {
    let mut store = new_task_form_chat();
    store.send("Vẽ trục", "k1".into(), None, &[]);
    store.take_outbox();
    store.create_task("TSK-0120", "", json!({}));
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty(), "a second chat would open");
    assert_eq!(store.task_catalog().2.as_deref(), Some(super::TASK_FORM_OPENING));
}

#[test]
fn the_catalog_is_fetched_once_online_and_shown_at_once_in_a_new_chat_of_the_tab() {
    let mut store = Store::new(true);
    store.set_view(Some(tab(1)));
    store.connected();
    store.on_frame(Incoming::Res { id: "c2".into(), outcome: Ok(json!({"agents": [{"id": "a1", "name": "Kiến trúc"}], "defaultId": "a1"})) });
    let ahead = frames_of(&mut store, "sessions.cadTasks");
    assert_eq!(ahead.len(), 1);
    assert_eq!(ahead[0]["params"]["action"], "catalog");
    assert!(ahead[0]["params"].get("sessionId").is_none());
    let template = json!({"id": "TSK-0120", "title": "Kiểm tra", "fields": []});
    reply(&mut store, &ahead[0], json!({"catalog": [template.clone()]}));
    store.open_chat(None);
    store.take_outbox();
    assert_eq!(store.task_catalog(), (Some(vec![template.clone()]), false, None), "shown before it is asked");
    store.reload_agents(std::time::Instant::now());
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty(), "known for this tab");
    store.load_task_catalog();
    assert_eq!(frames_of(&mut store, "sessions.cadTasks").len(), 1, "the form still asks for the latest");
    assert_eq!(store.task_catalog(), (Some(vec![template]), true, None));
    store.set_view(Some(tab(2)));
    assert_eq!(store.task_catalog().0, None, "another drawing's catalog is not shown");
}

#[test]
fn an_old_pi_core_is_not_asked_ahead_again() {
    let mut store = Store::new(true);
    store.set_view(Some(tab(1)));
    store.connected();
    store.on_frame(Incoming::Res { id: "c2".into(), outcome: Ok(json!({"agents": [{"id": "a1", "name": "Kiến trúc"}], "defaultId": "a1"})) });
    let ahead = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &ahead, "bad_request", "sessionId must be a non-empty string");
    store.reload_agents(std::time::Instant::now());
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty());
}

#[test]
fn offline_the_task_form_sends_nothing_and_a_lost_request_fails() {
    let mut store = task_form_chat();
    store.load_task_catalog();
    store.take_outbox();
    store.lost();
    assert_eq!(store.task_catalog().2.as_deref(), Some(super::OFFLINE));
    store.create_task("TSK-0120", "", json!({}));
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty());
}

#[test]
fn the_quiet_task_list_of_an_old_pi_core_shows_no_error() {
    let mut store = online();
    store.open_chat(Some("s1"));
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(&mut store, &history, json!({"sessionKey": "web:u:s1", "approvals": [], "messages": []}));
    let list = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &list, "not_found", "Unknown method: sessions.cadTasks");
    assert_eq!(store.current(&HashMap::new()).unwrap().error, None);
    assert_eq!(store.task_cards(), (Vec::new(), false));
}

#[test]
fn create_needs_the_drawing_tab() {
    let mut store = online();
    store.open_chat(Some("s1"));
    store.take_outbox();
    store.create_task("TSK-0120", "", json!({}));
    assert!(frames_of(&mut store, "sessions.cadTasks").is_empty());
    assert!(store.task_catalog().2.is_some_and(|error| error.contains("bản vẽ")));
}

#[test]
fn a_history_without_assign_task_still_asks_for_the_list() {
    let mut store = online();
    store.open_chat(Some("s1"));
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(
        &mut store,
        &history,
        json!({"sessionKey": "web:u:s1", "approvals": [],
        "messages": [{"role": "user", "content": "Chào", "attachments": []}, {"role": "assistant", "content": [{"type": "text", "text": "Chào bạn"}]}]}),
    );
    let lists = frames_of(&mut store, "sessions.cadTasks");
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0]["params"], json!({"sessionId": "s1", "action": "list", "form": 3}));
    let card = json!({"id": "t1", "revision": 1, "state": "NEW"});
    reply(&mut store, &lists[0], json!({"tasks": [card.clone()]}));
    assert_eq!(store.task_cards(), (vec![card], false), "a task made from the form shows again");
}

#[test]
fn a_pi_core_without_task_lists_is_not_asked_again_until_the_next_connection() {
    let mut store = online();
    let open = |store: &mut Store, id: &str| {
        store.open_chat(Some(id));
        let history = frames_of(store, "sessions.history").remove(0);
        reply(store, &history, json!({"sessionKey": format!("web:u:{id}"), "approvals": [], "messages": []}));
        frames_of(store, "sessions.cadTasks")
    };
    let list = open(&mut store, "s1").remove(0);
    refuse(&mut store, &list, "not_found", "Unknown method: sessions.cadTasks");
    assert!(open(&mut store, "s2").is_empty(), "not asked again on this connection");
    store.lost();
    store.connected();
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(&mut store, &history, json!({"sessionKey": "web:u:s2", "approvals": [], "messages": []}));
    assert_eq!(frames_of(&mut store, "sessions.cadTasks").len(), 1, "asked again after reconnecting");
}

#[test]
fn a_chat_pi_core_does_not_know_keeps_the_list_for_other_chats() {
    let mut store = online();
    store.open_chat(Some("s1"));
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(&mut store, &history, json!({"sessionKey": "web:u:s1", "approvals": [], "messages": []}));
    let list = frames_of(&mut store, "sessions.cadTasks").remove(0);
    refuse(&mut store, &list, "not_found", "Session not found");
    store.open_chat(Some("s2"));
    let history = frames_of(&mut store, "sessions.history").remove(0);
    reply(&mut store, &history, json!({"sessionKey": "web:u:s2", "approvals": [], "messages": []}));
    assert_eq!(frames_of(&mut store, "sessions.cadTasks").len(), 1);
}

/// A V4 template (pi-core with `tasks.catalog_v4`): sections, kinds, options, risk and review.
fn v4_template() -> Value {
    json!({"id": "STR-14", "title": "Vẽ mặt bằng kết cấu", "output": "Bản vẽ", "criteria": "Đúng trục", "group": "Kết cấu",
        "risk": "R3", "review": "Q0 kiểm tra tự động · Q2 kiểm độc lập bắt buộc", "stages": "Thiết kế cơ sở",
        "fields": [
            {"key": "pih_0179_1", "label": "Bản vẽ", "value": "Tầng 3", "fixed": true, "required": false, "section": "main", "kind": "text"},
            {"key": "pih_str14_scope", "label": "Phạm vi", "value": "Toàn bộ", "fixed": false, "required": false,
                "section": "main", "kind": "choice", "options": ["Toàn bộ", "Theo nhóm"]},
            {"key": "pih_str14_due", "label": "Hạn hoàn thành", "value": "", "fixed": false, "required": false, "section": "main", "kind": "date"},
            {"key": "pih_str14_axes", "label": "Lưới trục", "value": "", "fixed": false, "required": true, "section": "input", "kind": "text"}]})
}

#[test]
fn every_task_call_names_form_3_and_v4_answers_reach_the_panel_whole() {
    let mut store = task_form_chat();
    store.load_task_catalog();
    let catalog = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert_eq!(catalog["params"]["form"], 3);
    reply(&mut store, &catalog, json!({"catalog": [v4_template()]}));
    assert_eq!(store.task_catalog(), (Some(vec![v4_template()]), false, None), "groups, risk and field sections are kept");

    store.create_task("STR-14", "", json!({"pih_str14_scope": "Toàn bộ", "pih_str14_due": "", "pih_str14_axes": ""}));
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert_eq!((create["params"]["action"].as_str(), &create["params"]["form"]), (Some("create"), &json!(3)));
    let card = json!({"id": "t1", "revision": 1, "state": "CLARIFY", "title": "STR-14 · Vẽ mặt bằng kết cấu", "group": "Kết cấu",
        "risk": "R3", "review": "Q0 · Q2", "stages": "Thiết kế cơ sở", "warning": "Thiếu Lưới trục", "fields": v4_template()["fields"].clone()});
    reply(&mut store, &create, json!({"tasks": [card.clone()]}));
    assert_eq!(store.task_cards(), (vec![card.clone()], false));

    for action in ["edit", "confirm", "start", "list"] {
        store.task_action(json!({"action": action, "taskId": "t1", "revision": 1, "values": {"pih_str14_axes": "A-D"}}));
        let asked = frames_of(&mut store, "sessions.cadTasks").remove(0);
        assert_eq!((asked["params"]["action"].as_str(), &asked["params"]["form"]), (Some(action), &json!(3)));
        assert_eq!(asked["params"]["sessionId"], "s1");
        reply(&mut store, &asked, json!({"tasks": [card.clone()]}));
    }
}

#[test]
fn a_form_3_task_goes_with_its_files_and_an_edit_with_the_whole_list() {
    let mut store = task_form_chat();
    let files = vec![json!({"id": "f-1", "field": "pih_str14_arch"}), json!({"id": "f-2", "field": null})];
    store.create_task_with_files("STR-14", "Vẽ", json!({"pih_str14_axes": ""}), files.clone());
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert_eq!((create["params"]["action"].as_str(), &create["params"]["form"]), (Some("create"), &json!(3)));
    assert_eq!(create["params"]["files"], Value::Array(files), "the form's files, by field");
    let card = json!({"id": "t1", "revision": 1, "state": "NEW", "form": 3, "files": [{"id": "f-1", "name": "KT.pdf", "size": 9, "field": "pih_str14_arch"}]});
    reply(&mut store, &create, json!({"tasks": [card.clone()]}));
    assert_eq!(store.task_cards(), (vec![card], false), "the card's files reach the panel");

    store.create_task_with_files("STR-14", "", json!({}), Vec::new());
    let create = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert!(create["params"].get("files").is_none(), "no files, no key");
    reply(&mut store, &create, json!({"tasks": []}));

    // An edit keeps its whole list, an empty one too (every file dropped).
    store.task_action(json!({"action": "edit", "taskId": "t1", "revision": 1, "values": {}, "files": []}));
    let edit = frames_of(&mut store, "sessions.cadTasks").remove(0);
    assert_eq!((edit["params"]["form"].clone(), edit["params"]["files"].clone()), (json!(3), json!([])));
}

#[test]
fn a_v3_answer_to_form_3_still_shows() {
    // pi-core with the flag off (or older) ignores `form` and answers as before.
    let mut store = task_form_chat();
    store.load_task_catalog();
    let catalog = frames_of(&mut store, "sessions.cadTasks").remove(0);
    let template = json!({"id": "TSK-0179", "title": "Kiểm tra", "output": "", "criteria": "",
        "fields": [{"key": "pih_0179_1", "label": "Bản vẽ", "fixed": true, "value": "Tầng 3"}, {"key": "pih_0179_2", "label": "Phạm vi", "value": ""}]});
    reply(&mut store, &catalog, json!({"catalog": [template.clone()]}));
    assert_eq!(store.task_catalog(), (Some(vec![template]), false, None));
}

#[test]
fn files_being_read_when_the_connection_drops_count_as_read_once_it_is_back() {
    let mut store = online();
    let reading = store.upload("a.pdf", b"%PDF");
    let read = store.upload("b.pdf", b"%PDF");
    let going = store.upload_file("c.pdf", std::path::PathBuf::from("c.pdf"), 4);
    let asked = frames_of(&mut store, "files.upload");
    reply(&mut store, &asked[0], json!({"id": "f-a", "name": "a.pdf", "size": 4, "extractStatus": "pending"}));
    reply(&mut store, &asked[1], json!({"id": "f-b", "name": "b.pdf", "size": 4, "extractStatus": "ready"}));
    let status = |store: &Store, key: u64| store.upload_state(key).map(|upload| upload.status);
    assert_eq!(status(&store, reading), Some(UploadStatus::Processing));
    store.lost();
    assert_eq!(status(&store, reading), Some(UploadStatus::Processing), "offline nothing changes");
    store.connected();
    assert_eq!(status(&store, reading), Some(UploadStatus::Ready("f-a".into())), "its file.progress went with the connection");
    assert_eq!(status(&store, read), Some(UploadStatus::Ready("f-b".into())));
    assert_eq!(status(&store, going), Some(UploadStatus::Uploading), "a tus upload goes on");
    // pi-core may still say it could not read it.
    store.on_frame(event(json!({"type": "file.progress", "fileId": "f-a", "status": "failed", "error": "Không đọc được."})));
    assert!(matches!(status(&store, reading), Some(UploadStatus::Failed(_))));
}
