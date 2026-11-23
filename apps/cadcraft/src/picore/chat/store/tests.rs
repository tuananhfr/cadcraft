use std::collections::HashMap;

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::ChatMessage;

use super::super::frames::Incoming;
use super::Store;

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
    let queued = runs(&mut store);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0]["params"]["sessionId"], "s1");
    assert_eq!(queued[0]["params"]["cadPointing"], pointing());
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
