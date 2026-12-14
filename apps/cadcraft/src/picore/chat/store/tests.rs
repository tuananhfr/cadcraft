use std::collections::HashMap;

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatMessage, TabChat};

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
    assert_eq!(list["params"], json!({"sessionId":"s1","action":"list"}));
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
