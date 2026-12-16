//! The chat client against a local tungstenite server on `127.0.0.1:0` that plays pi-core's `/ws`.
#![expect(clippy::result_large_err, reason = "tungstenite's handshake callback returns its HTTP response as the error")]

use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};
use tungstenite::protocol::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{Error, Message, WebSocket};

use cadcraft_ui_egui::assistant::{
    Agent, AgentChoice, Approval, ApprovalDecision, AssistantHost, ChatKind, ChatLink, ChatMessage, CheckReport, CheckRow, CheckStatus, DelegateCard,
    DelegateStatus, DelegateTask, FieldKind, FileFetch, FormCard, FormField, FormState, IndependentCheck, Ledger, LedgerCheck, LedgerCheckStatus,
    LedgerWrite, SearchHit, StepStatus, UploadStatus, Verdict,
};

use super::{DesktopAssistant, client};

const WINDOW: &str = "0123456789abcdef0123456789abcdef";

fn fast() -> client::Timing {
    client::Timing {
        backoff_start: Duration::from_millis(50),
        backoff_max: Duration::from_millis(400),
        idle: Duration::from_secs(10),
        ping: Duration::from_secs(10),
    }
}

fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    (listener, server)
}

#[derive(Debug, Default)]
struct Upgraded {
    path: String,
    authorization: Option<String>,
    origin: Option<String>,
}

/// pi-core's side of one chat socket.
struct Peer {
    socket: WebSocket<TcpStream>,
}

impl Peer {
    fn accept(listener: &TcpListener) -> (Peer, Upgraded) {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut upgraded = Upgraded::default();
        let socket = tungstenite::accept_hdr(stream, |request: &Upgrade, response: Response| {
            let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
            upgraded = Upgraded { path: request.uri().path().to_owned(), authorization: header("authorization"), origin: header("origin") };
            Ok(response)
        })
        .unwrap();
        socket.get_ref().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        (Peer { socket }, upgraded)
    }

    /// The next frame from the app, polling the app meanwhile so its requests go out; `None` after `wait`.
    fn next_within(&mut self, chat: &DesktopAssistant, wait: Duration) -> Option<Value> {
        let until = Instant::now() + wait;
        loop {
            chat.poll();
            match self.socket.read() {
                Ok(Message::Text(text)) => return Some(serde_json::from_str(text.as_str()).unwrap()),
                Ok(_) => {}
                Err(Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(error) => panic!("the chat socket ended: {error}"),
            }
            if Instant::now() > until {
                return None;
            }
        }
    }

    /// The next request for `method`, answering the start-up requests on the way.
    fn expect(&mut self, chat: &DesktopAssistant, method: &str) -> Value {
        loop {
            let frame = self.next_within(chat, Duration::from_secs(10)).unwrap_or_else(|| panic!("no {method} request"));
            assert_eq!(frame["type"], "req", "{frame}");
            if frame["method"] == "sessions.cadTasks" {
                // Every task call names the V4 form; pi-core without it ignores the key.
                assert_eq!(frame["params"]["form"], 2, "{frame}");
            }
            match frame["method"].as_str().unwrap() {
                found if found == method => return frame,
                "sessions.list" => self.reply(&frame, json!({"sessions": []})),
                "agents.cad" => self.reply(&frame, json!({"agents": [{"id": "a1", "name": "CAD"}], "defaultId": "a1"})),
                "projects.cad" => self.reply(&frame, json!({"projects": []})),
                // Asked on loading every chat with an id, for tasks made from the form.
                "sessions.cadTasks" if frame["params"]["action"] == "list" => self.reply(&frame, json!({"tasks": []})),
                // Fetched ahead once the agents answer, so "Giao việc" shows its templates at once.
                "sessions.cadTasks" if frame["params"]["action"] == "catalog" => self.reply(&frame, json!({"catalog": []})),
                other => panic!("expected {method}, got {other}: {frame}"),
            }
        }
    }

    fn reply(&mut self, request: &Value, payload: Value) {
        let frame = json!({"type": "res", "id": request["id"], "ok": true, "payload": payload});
        self.socket.send(Message::text(frame.to_string())).unwrap();
    }

    fn fail(&mut self, request: &Value, code: &str, message: &str) {
        let frame = json!({"type": "res", "id": request["id"], "ok": false, "error": {"code": code, "message": message}});
        self.socket.send(Message::text(frame.to_string())).unwrap();
    }

    fn event(&mut self, payload: Value) {
        let frame = json!({"type": "event", "event": payload["type"], "payload": payload});
        self.socket.send(Message::text(frame.to_string())).unwrap();
    }
}

fn wait_for(chat: &DesktopAssistant, what: &str, want: impl Fn(&DesktopAssistant) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !want(chat) {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        chat.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A connected client whose start-up requests were answered: agent `a1` is selected.
fn online() -> (TcpListener, DesktopAssistant, Peer) {
    let (listener, server) = listen();
    let chat = DesktopAssistant::with_timing(egui::Context::default(), fast());
    chat.connect(&server, "device-token-1", WINDOW);
    let (mut peer, _) = Peer::accept(&listener);
    wait_for(&chat, "online", |chat| chat.state() == ChatLink::Online);
    for _ in 0..3 {
        let frame = peer.next_within(&chat, Duration::from_secs(10)).unwrap();
        match frame["method"].as_str().unwrap() {
            "sessions.list" => peer.reply(&frame, json!({"sessions": []})),
            "agents.cad" => peer.reply(&frame, json!({"agents": [{"id": "a1", "name": "CAD"}], "defaultId": "a1"})),
            "projects.cad" => peer.reply(&frame, json!({"projects": []})),
            other => panic!("unexpected start-up request {other}"),
        }
    }
    wait_for(&chat, "the agents", |chat| chat.agents().loaded);
    (listener, chat, peer)
}

/// Opens chat `id` and answers its history with `messages`, then its attach with `active`.
fn open(chat: &DesktopAssistant, peer: &mut Peer, id: &str, messages: Value, active: Value) {
    chat.open_chat(Some(id));
    let history = peer.expect(chat, "sessions.history");
    assert_eq!(history["params"], json!({"sessionId": id}));
    peer.reply(&history, json!({"sessionKey": format!("web:u1:{id}"), "kind": "chat", "approvals": [], "messages": messages}));
    let attach = peer.expect(chat, "sessions.attach");
    assert_eq!(attach["params"], json!({"sessionId": id}));
    let live = !active.is_null();
    peer.reply(&attach, json!({"active": active}));
    wait_for(chat, "the chat", |chat| chat.current().is_some_and(|c| !c.loading && c.running == live));
}

fn active_run(run_id: &str, streaming: &str) -> Value {
    json!({"runId": run_id, "streamingText": streaming, "pendingApprovals": [], "runningToolCallIds": []})
}

fn messages(chat: &DesktopAssistant) -> Vec<ChatMessage> {
    chat.current().map(|c| c.messages).unwrap_or_default()
}

#[test]
fn connects_with_the_device_bearer_and_no_origin() {
    let (listener, server) = listen();
    let chat = DesktopAssistant::with_timing(egui::Context::default(), fast());
    assert_eq!(chat.state(), ChatLink::Unpaired);
    chat.connect(&server, "device-token-1", WINDOW);
    assert_eq!(chat.state(), ChatLink::Connecting);
    let (mut peer, upgraded) = Peer::accept(&listener);
    assert_eq!(upgraded.path, "/ws");
    assert_eq!(upgraded.authorization.as_deref(), Some("Bearer device-token-1"));
    assert_eq!(upgraded.origin, None, "pi-core refuses a bearer that comes with an Origin");
    wait_for(&chat, "online", |chat| chat.state() == ChatLink::Online);
    let mut asked: Vec<String> =
        (0..2).map(|_| peer.next_within(&chat, Duration::from_secs(10)).unwrap()["method"].as_str().unwrap().to_owned()).collect();
    asked.sort();
    assert_eq!(asked, ["agents.cad", "sessions.list"]);
    // The same server and token again keeps the live connection.
    chat.connect(&server, "device-token-1", WINDOW);
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(listener.accept().is_err(), "a second connection was made");
    assert!(client::chat_url("http://example.com", WINDOW).is_err());
    chat.disconnect();
    assert_eq!(chat.state(), ChatLink::Unpaired);
}

#[test]
fn chat_url_names_the_window() {
    assert_eq!(client::chat_url("https://pi.example", WINDOW).unwrap(), format!("wss://pi.example/ws?window={WINDOW}"));
    assert_eq!(client::chat_url("https://pi-core.tekshot.ai/", WINDOW).unwrap(), format!("wss://pi-core.tekshot.ai/ws?window={WINDOW}"));
}

#[test]
fn history_then_attach_builds_the_conversation() {
    let (_listener, chat, mut peer) = online();
    chat.inner.borrow_mut().titles.insert("7".into(), "Tầng 2".into());
    chat.open_chat(Some("s1"));
    assert!(chat.current().unwrap().loading);
    let history = peer.expect(&chat, "sessions.history");
    assert_eq!(history["params"], json!({"sessionId": "s1"}));
    let messages_ = json!([
        {"role": "user", "seq": 0, "content": [{"type": "text", "text": "<runtime_context>\nviewing: Tầng 2\n</runtime_context>"}, {"type": "text", "text": "Vẽ lưới trục"}],
         "attachments": [{"id": "f1", "name": "mau.png", "mime": "image/png", "size": 3}]},
        {"role": "assistant", "seq": 1, "content": [{"type": "text", "text": "Tôi sẽ vẽ."}, {"type": "toolCall", "id": "t1", "name": "cad_command", "arguments": {"text": "line 0,0 10,0", "drawing": "7"}}]},
        {"role": "toolResult", "toolCallId": "t1", "toolName": "cad_command", "content": [{"type": "text", "text": "Line drawn."}], "isError": false,
         "details": {"files": [{"id": "f2", "name": "xem.png", "mime": "image/png", "size": 10}]}},
        {"role": "assistant", "seq": 3, "content": [{"type": "toolCall", "id": "t2", "name": "cad_render", "arguments": {}}]},
        {"role": "compaction_divider"},
        {"role": "assistant", "seq": 4, "content": [{"type": "text", "text": "Xong."}], "stopReason": "stop"}
    ]);
    let approvals = json!([
        {"id": "ap1", "toolName": "cad_command", "args": {"text": "erase all"}, "details": [{"label": "Lệnh", "value": "ERASE"}], "status": "pending"},
        {"id": "ap0", "toolName": "cad_save", "args": {}, "details": null, "status": "allowed"}
    ]);
    peer.reply(&history, json!({"sessionKey": "web:u1:s1", "kind": "chat", "approvals": approvals, "messages": messages_}));
    // Attach only after the history, so its live run lands on top of what was loaded.
    let attach = peer.expect(&chat, "sessions.attach");
    assert_eq!(attach["params"], json!({"sessionId": "s1"}));
    peer.reply(&attach, json!({"active": null}));
    // The attach answer settles the call that never finished.
    wait_for(&chat, "the attach", |chat| !messages(chat).iter().any(|m| matches!(m, ChatMessage::Tool { ok: None, .. })));
    let conversation = chat.current().unwrap();
    assert_eq!(conversation.id.as_deref(), Some("s1"));
    assert_eq!(
        conversation.messages,
        [
            ChatMessage::User("Vẽ lưới trục".into()),
            ChatMessage::File { id: "f1".into(), name: "mau.png".into(), mime: "image/png".into(), size: 3 },
            ChatMessage::Assistant("Tôi sẽ vẽ.".into()),
            ChatMessage::Tool { name: "cad_command".into(), drawing_title: Some("Tầng 2".into()), ok: Some(true), detail: "Line drawn.".into() },
            ChatMessage::File { id: "f2".into(), name: "xem.png".into(), mime: "image/png".into(), size: 10 },
            // No result and no run going: it never finished.
            ChatMessage::Tool { name: "cad_render".into(), drawing_title: None, ok: Some(false), detail: String::new() },
            ChatMessage::Assistant("Xong.".into()),
        ]
    );
    assert_eq!(
        conversation.approvals,
        [Approval {
            id: "ap1".into(),
            tool: "cad_command".into(),
            details: vec![("Lệnh".into(), "ERASE".into())],
            args: r#"{"text":"erase all"}"#.into(),
            always_allowed: true,
            awaiting_reviewer: false,
        }]
    );
    assert!(!conversation.running);
    assert_eq!(conversation.streaming, None);
}

#[test]
fn text_deltas_stream_into_streaming_and_run_end_commits_the_message() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([{"role": "user", "content": "Chào", "attachments": []}]), active_run("r1", "Xin "));
    let conversation = chat.current().unwrap();
    assert!(conversation.running);
    assert_eq!(conversation.streaming.as_deref(), Some("Xin "));
    peer.event(json!({"type": "text.delta", "runId": "r1", "delta": "chào"}));
    peer.event(json!({"type": "text.delta", "runId": "r-other-chat", "delta": "!!"}));
    wait_for(&chat, "the delta", |chat| chat.current().unwrap().streaming.as_deref() == Some("Xin chào"));
    peer.event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "t1", "toolName": "cad_command"}));
    wait_for(&chat, "the tool", |chat| messages(chat).len() == 3);
    assert_eq!(chat.current().unwrap().streaming, None, "text before a tool call is its own message");
    assert_eq!(messages(&chat)[2], ChatMessage::Tool { name: "cad_command".into(), drawing_title: None, ok: None, detail: String::new() });
    peer.event(json!({"type": "tool.end", "runId": "r1", "toolCallId": "t1", "toolName": "cad_command", "isError": true, "errorText": "busy"}));
    peer.event(json!({"type": "text.delta", "runId": "r1", "delta": "Đã vẽ."}));
    peer.event(json!({"type": "run.end", "runId": "r1", "status": "completed", "text": "Đã vẽ.", "assistantSeq": 4, "usage": {}}));
    wait_for(&chat, "the end", |chat| !chat.current().unwrap().running);
    let conversation = chat.current().unwrap();
    assert_eq!(conversation.streaming, None);
    assert_eq!(
        conversation.messages,
        [
            ChatMessage::User("Chào".into()),
            ChatMessage::Assistant("Xin chào".into()),
            ChatMessage::Tool { name: "cad_command".into(), drawing_title: None, ok: Some(false), detail: "busy".into() },
            ChatMessage::Assistant("Đã vẽ.".into()),
        ]
    );
    // The history is read again for what live events leave out (each call's drawing, its result).
    let refresh = peer.expect(&chat, "sessions.history");
    assert_eq!(refresh["params"], json!({"sessionId": "s1"}));
}

#[test]
fn send_on_a_new_chat_adopts_the_returned_session_id() {
    let (_listener, chat, mut peer) = online();
    chat.open_chat(None);
    assert_eq!(chat.current().unwrap().id, None);
    chat.send("Vẽ trục", None, &[]);
    // A second message before pi-core named the chat waits for the name.
    chat.send("Thêm cột", None, &[]);
    let run = peer.expect(&chat, "agent.run");
    let params = &run["params"];
    assert_eq!((params["agentId"].as_str(), params["text"].as_str()), (Some("a1"), Some("Vẽ trục")), "{run}");
    assert!(params.get("sessionId").is_none(), "{run}");
    let key = params["idempotencyKey"].as_str().unwrap().to_owned();
    let uuid = key.as_bytes();
    assert_eq!(uuid.len(), 36, "{key}");
    assert!([8, 13, 18, 23].iter().all(|&dash| uuid[dash] == b'-') && uuid[14] == b'4', "a v4 UUID: {key}");
    assert!(peer.next_within(&chat, Duration::from_millis(200)).is_none(), "the second message went out before the chat had an id");
    peer.reply(&run, json!({"runId": "r1", "sessionId": "s-new", "steered": false, "replayed": false}));
    // The new chat joins the list.
    let list = peer.expect(&chat, "sessions.list");
    peer.reply(&list, json!({"sessions": [{"sessionId": "s-new", "agentId": "a1", "title": "Trục", "lastActiveAt": "2026-11-12T08:00:00.000Z"}]}));
    wait_for(&chat, "the list", |chat| !chat.chats().is_empty());
    assert_eq!(chat.chats()[0].title, "Trục");
    let conversation = chat.current().unwrap();
    assert_eq!(conversation.id.as_deref(), Some("s-new"));
    assert!(conversation.running);
    assert_eq!(conversation.messages, [ChatMessage::User("Vẽ trục".into())]);
    assert_eq!(conversation.waiting, ["Thêm cột"]);
    assert!(peer.next_within(&chat, Duration::from_millis(200)).is_none(), "the second message waits for the first run's end");
    peer.event(json!({"type": "run.end", "runId": "r1", "status": "completed", "text": "Đã vẽ trục."}));
    let history = peer.expect(&chat, "sessions.history");
    let answered = json!([
        {"role": "user", "content": "Vẽ trục", "attachments": []},
        {"role": "assistant", "content": [{"type": "text", "text": "Đã vẽ trục."}]}
    ]);
    peer.reply(&history, json!({"sessionKey": "web:u1:s-new", "approvals": [], "messages": answered}));
    let queued = peer.expect(&chat, "agent.run");
    assert_eq!(queued["params"]["sessionId"], "s-new");
    assert_eq!(queued["params"]["text"], "Thêm cột");
    assert_ne!(queued["params"]["idempotencyKey"].as_str(), Some(key.as_str()));
    assert_eq!(
        messages(&chat),
        [ChatMessage::User("Vẽ trục".into()), ChatMessage::Assistant("Đã vẽ trục.".into()), ChatMessage::User("Thêm cột".into())]
    );
}

#[test]
fn stop_sends_agent_abort() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    chat.stop();
    let abort = peer.expect(&chat, "agent.abort");
    assert_eq!(abort["params"], json!({"sessionId": "s1"}));
    peer.reply(&abort, json!({"aborted": true}));
}

#[test]
fn approval_requested_shows_and_approve_sends_the_decision() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    let approval = |id: &str| json!({"type": "approval.requested", "runId": "r1", "approval": {"id": id, "toolCallId": "t1", "toolName": "cad_command", "args": {"text": "erase all"}, "details": null, "level": "write"}});
    peer.event(approval("ap1"));
    wait_for(&chat, "the approval", |chat| !chat.current().unwrap().approvals.is_empty());
    assert_eq!(
        chat.current().unwrap().approvals[0],
        Approval {
            id: "ap1".into(),
            tool: "cad_command".into(),
            details: vec![],
            args: r#"{"text":"erase all"}"#.into(),
            always_allowed: true,
            awaiting_reviewer: false,
        }
    );
    chat.approve("ap1", ApprovalDecision::AlwaysAllow);
    assert!(chat.current().unwrap().approvals.is_empty());
    let sent = peer.expect(&chat, "agent.approve");
    assert_eq!(sent["params"], json!({"approvalId": "ap1", "decision": "allow", "always": true}));
    peer.reply(&sent, json!({}));
    peer.event(approval("ap2"));
    wait_for(&chat, "the second approval", |chat| !chat.current().unwrap().approvals.is_empty());
    chat.approve("ap2", ApprovalDecision::Deny);
    assert_eq!(peer.expect(&chat, "agent.approve")["params"], json!({"approvalId": "ap2", "decision": "deny", "always": false}));
    peer.event(approval("ap3"));
    wait_for(&chat, "the third approval", |chat| !chat.current().unwrap().approvals.is_empty());
    chat.approve("ap3", ApprovalDecision::Allow);
    assert_eq!(peer.expect(&chat, "agent.approve")["params"], json!({"approvalId": "ap3", "decision": "allow", "always": false}));
    // Decided elsewhere (the web app): the card goes.
    peer.event(approval("ap4"));
    wait_for(&chat, "the fourth approval", |chat| !chat.current().unwrap().approvals.is_empty());
    peer.event(json!({"type": "approval.resolved", "runId": "r1", "approvalId": "ap4", "toolCallId": "t1", "status": "allowed"}));
    wait_for(&chat, "the resolution", |chat| chat.current().unwrap().approvals.is_empty());
}

#[test]
fn approval_level_and_reviewers_are_read() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    let approval = |id: &str, level: Value, reviewers: Value| {
        let mut approval = json!({"id": id, "toolCallId": "t1", "toolName": "cad_command", "args": {}, "details": null});
        if !level.is_null() {
            approval["level"] = level;
        }
        if reviewers != json!("absent") {
            approval["reviewerIds"] = reviewers;
        }
        json!({"type": "approval.requested", "runId": "r1", "approval": approval})
    };
    peer.event(approval("ap1", json!("always"), json!(["u2", "u3"])));
    peer.event(approval("ap2", json!("write"), Value::Null));
    peer.event(approval("ap3", Value::Null, json!("absent")));
    wait_for(&chat, "three approvals", |chat| chat.current().unwrap().approvals.len() == 3);
    let read: Vec<_> =
        chat.current().unwrap().approvals.iter().map(|approval| (approval.id.clone(), approval.always_allowed, approval.awaiting_reviewer)).collect();
    assert_eq!(read, [("ap1".to_owned(), false, true), ("ap2".to_owned(), true, false), ("ap3".to_owned(), true, false)]);
}

#[test]
fn reconnect_reattaches_the_open_chat() {
    let (listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([{"role": "user", "content": "Chào", "attachments": []}]), Value::Null);
    drop(peer);
    wait_for(&chat, "offline", |chat| chat.state() == ChatLink::Offline);
    assert_eq!(messages(&chat), [ChatMessage::User("Chào".into())], "what was loaded stays readable");
    let (mut second, upgraded) = Peer::accept(&listener);
    assert_eq!(upgraded.authorization.as_deref(), Some("Bearer device-token-1"));
    wait_for(&chat, "online again", |chat| chat.state() == ChatLink::Online);
    let history = second.expect(&chat, "sessions.history");
    assert_eq!(history["params"], json!({"sessionId": "s1"}));
    second.reply(&history, json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": [{"role": "user", "content": "Chào", "attachments": []}]}));
    let attach = second.expect(&chat, "sessions.attach");
    assert_eq!(attach["params"], json!({"sessionId": "s1"}));
    second.reply(&attach, json!({"active": active_run("r2", "Đang")}));
    wait_for(&chat, "the run", |chat| chat.current().unwrap().running);
    second.event(json!({"type": "text.delta", "runId": "r2", "delta": " vẽ"}));
    wait_for(&chat, "the delta", |chat| chat.current().unwrap().streaming.as_deref() == Some("Đang vẽ"));
}

#[test]
fn close_4401_goes_unpaired() {
    let (listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), Value::Null);
    peer.socket.close(Some(CloseFrame { code: CloseCode::from(4401), reason: tungstenite::Utf8Bytes::from_static("revoked") })).unwrap();
    let _ = peer.socket.flush();
    wait_for(&chat, "unpaired", |chat| chat.state() == ChatLink::Unpaired);
    assert_eq!(chat.current(), None);
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(listener.accept().is_err(), "the app connected again after 4401");
    assert_eq!(chat.state(), ChatLink::Unpaired);
}

#[test]
fn files_read_fills_the_cache_once() {
    let (_listener, chat, mut peer) = online();
    assert_eq!(chat.file("f1"), FileFetch::Pending);
    assert_eq!(chat.file("f1"), FileFetch::Pending);
    let read = peer.expect(&chat, "files.read");
    assert_eq!(read["params"], json!({"fileId": "f1"}));
    peer.reply(&read, json!({"name": "xem.png", "mime": "image/png", "size": 3, "data": "AQID"}));
    wait_for(&chat, "the file", |chat| chat.file("f1") != FileFetch::Pending);
    assert_eq!(chat.file("f1"), FileFetch::Ready(vec![1u8, 2, 3].into(), "image/png".into()));
    assert!(peer.next_within(&chat, Duration::from_millis(300)).is_none(), "the file was asked for twice");
    assert_eq!(chat.file("big"), FileFetch::Pending);
    let refused = peer.expect(&chat, "files.read");
    peer.fail(&refused, "too_large", "File is larger than 50 MiB");
    wait_for(&chat, "the refusal", |chat| chat.file("big") != FileFetch::Pending);
    assert_eq!(chat.file("big"), FileFetch::Failed("Tệp lớn hơn 50 MB.".into()));
}

#[test]
fn agents_cad_selects_the_default() {
    let (listener, server) = listen();
    let chat = DesktopAssistant::with_timing(egui::Context::default(), fast());
    chat.connect(&server, "t", WINDOW);
    let (mut peer, _) = Peer::accept(&listener);
    assert_eq!(chat.agents(), AgentChoice::default());
    let agents = peer.expect(&chat, "agents.cad");
    assert_eq!(agents["params"], json!({}));
    peer.reply(&agents, json!({"agents": [{"id": "a1", "name": "Kiến trúc"}, {"id": "a2", "name": "Kết cấu"}], "defaultId": "a2"}));
    wait_for(&chat, "the agents", |chat| chat.agents().loaded);
    let both = vec![Agent { id: "a1".into(), name: "Kiến trúc".into() }, Agent { id: "a2".into(), name: "Kết cấu".into() }];
    assert_eq!(chat.agents(), AgentChoice { agents: both, selected: Some("a2".into()), loaded: true });
    chat.select_agent("a1");
    chat.select_agent("not-an-agent");
    assert_eq!(chat.agents().selected.as_deref(), Some("a1"));
    // A pi-core without the panel's methods.
    let (listener, server) = listen();
    let old = DesktopAssistant::with_timing(egui::Context::default(), fast());
    old.connect(&server, "t", WINDOW);
    let (mut peer, _) = Peer::accept(&listener);
    let agents = peer.expect(&old, "agents.cad");
    peer.fail(&agents, "not_found", "Unknown method: agents.cad");
    wait_for(&old, "unsupported", |chat| chat.state() == ChatLink::Unsupported);
}

#[test]
fn a_web_only_message_kind_maps_to_unsupported() {
    let (_listener, chat, mut peer) = online();
    let messages_ = json!([
        {"role": "user", "content": "Lập kế hoạch", "attachments": []},
        {"role": "researchCard", "content": []},
        {"role": "assistant", "content": [{"type": "text", "text": "Kết quả"}]},
        {"role": "user", "notice": "Calculation job finished", "content": "job done"},
        {"role": "assistant", "content": [{"type": "toolCall", "id": "p1", "name": "update_plan", "arguments": {}}]}
    ]);
    open(&chat, &mut peer, "s1", messages_, Value::Null);
    assert_eq!(
        messages(&chat),
        [ChatMessage::User("Lập kế hoạch".into()), ChatMessage::Unsupported, ChatMessage::Assistant("Kết quả".into()), ChatMessage::Unsupported]
    );
}

#[test]
fn a_server_that_refuses_the_bearer_is_unsupported() {
    let (listener, server) = listen();
    let chat = DesktopAssistant::with_timing(egui::Context::default(), fast());
    chat.connect(&server, "t", WINDOW);
    let (stream, _) = listener.accept().unwrap();
    let refused = tungstenite::accept_hdr(stream, |_: &Upgrade, _: Response| {
        let mut response = ErrorResponse::new(Some("Not signed in".into()));
        *response.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED;
        Err(response)
    });
    assert!(refused.is_err());
    wait_for(&chat, "unsupported", |chat| chat.state() == ChatLink::Unsupported);
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(listener.accept().is_err(), "the app connected again after the refusal");
}

#[test]
fn replaced_mirrors_the_device_socket_and_take_over_is_reported_once() {
    crate::install_io();
    let mut app = cadcraft_ui_egui::CadApp::new(cadcraft_engine::Session::new(), cadcraft_ui_egui::Services::default());
    let (_listener, chat, _peer) = online();
    assert!(!chat.update(&mut app, true));
    assert_eq!(chat.state(), ChatLink::Replaced);
    chat.take_over();
    assert!(chat.update(&mut app, true));
    assert!(!chat.update(&mut app, false));
    assert_eq!(chat.state(), ChatLink::Online);
    let titles = chat.inner.borrow().titles.clone();
    assert_eq!(titles.len(), app.session.docs.len());
}

fn upload_status(chat: &DesktopAssistant, key: u64) -> Option<UploadStatus> {
    chat.upload_state(key).map(|upload| upload.status)
}

/// Uploads "a.png" and answers its `files.upload` with `extract_status`.
fn uploaded(chat: &DesktopAssistant, peer: &mut Peer, extract_status: &str) -> u64 {
    let key = chat.upload("a.png", Arc::from(vec![1u8, 2, 3]));
    let request = peer.expect(chat, "files.upload");
    peer.reply(&request, json!({"id": "f1", "name": "a.png", "mime": "image/png", "size": 3, "extractStatus": extract_status}));
    key
}

#[test]
fn upload_sends_files_upload_and_follows_progress() {
    let (_listener, chat, mut peer) = online();
    let key = chat.upload("a.png", Arc::from(vec![1u8, 2, 3]));
    assert_eq!(upload_status(&chat, key), Some(UploadStatus::Uploading));
    let request = peer.expect(&chat, "files.upload");
    assert_eq!(request["params"]["name"], "a.png");
    assert_eq!(request["params"]["data"], "AQID");
    assert_eq!(request["params"]["agentId"], "a1");
    peer.reply(&request, json!({"id": "f1", "name": "a.png", "mime": "image/png", "size": 3, "extractStatus": "pending"}));
    wait_for(&chat, "processing", |chat| upload_status(chat, key) == Some(UploadStatus::Processing));
    let upload = chat.upload_state(key).unwrap();
    assert_eq!((upload.name.as_str(), upload.mime.as_str(), upload.size), ("a.png", "image/png", 3));
    peer.event(json!({"type": "file.progress", "fileId": "f1", "status": "ready", "done": 1, "total": 1}));
    wait_for(&chat, "ready", |chat| upload_status(chat, key) == Some(UploadStatus::Ready("f1".into())));
}

/// pi-core's tus routes for one file, as the gateway answers them (or a pi-core without device uploads: 404).
/// Method, URL and headers of one request.
type Call = (String, String, Vec<(String, String)>);

struct Tus {
    calls: std::sync::Mutex<Vec<Call>>,
    sha256: String,
    here: bool,
}

const UPLOAD_ID: &str = "0b5f2c3e-8d7a-4c11-9f00-1234567890ab";

impl super::upload::HttpClient for Tus {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<super::upload::HttpResponse, String> {
        self.calls.lock().unwrap().push((method.to_owned(), url.to_owned(), headers.iter().map(|(n, v)| ((*n).to_owned(), v.clone())).collect()));
        let mut response = super::upload::HttpResponse::new(404, Vec::new());
        if !self.here {
            return Ok(response);
        }
        match method {
            "POST" => {
                response.status = 201;
                response.headers.push(("location".into(), format!("/api/uploads/{UPLOAD_ID}")));
            }
            "PATCH" => {
                response.status = 204;
                response.headers.push(("upload-offset".into(), body.map_or(0, <[u8]>::len).to_string()));
            }
            "GET" => {
                response.status = 200;
                let file = json!({"id": "f9", "name": "Mat bang.pdf", "mime": "application/pdf", "size": 8, "extractStatus": "pending", "sha256": self.sha256});
                response.body = file.to_string().into_bytes();
            }
            _ => {}
        }
        Ok(response)
    }
}

/// Like [`online`], with pi-core's uploads answered by `tus`.
fn online_with(tus: Arc<Tus>) -> (TcpListener, DesktopAssistant, Peer) {
    let (listener, server) = listen();
    let timing = super::upload::Timing { request: Duration::from_secs(1), retry: vec![Duration::from_millis(10)] };
    let chat = DesktopAssistant::with_uploads(egui::Context::default(), fast(), Some(tus), timing);
    chat.connect(&server, "device-token-1", WINDOW);
    let (mut peer, _) = Peer::accept(&listener);
    wait_for(&chat, "online", |chat| chat.state() == ChatLink::Online);
    for _ in 0..3 {
        let frame = peer.next_within(&chat, Duration::from_secs(10)).unwrap();
        match frame["method"].as_str().unwrap() {
            "sessions.list" => peer.reply(&frame, json!({"sessions": []})),
            "agents.cad" => peer.reply(&frame, json!({"agents": [{"id": "a1", "name": "CAD"}], "defaultId": "a1"})),
            "projects.cad" => peer.reply(&frame, json!({"projects": []})),
            other => panic!("unexpected start-up request {other}"),
        }
    }
    wait_for(&chat, "the agents", |chat| chat.agents().loaded);
    (listener, chat, peer)
}

fn file_on_disk(bytes: &[u8]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadcraft-chat-upload-{}-{}", std::process::id(), super::uuid_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Mat bang.pdf");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_file_on_disk_goes_up_through_tus_with_the_device_token_and_the_window() {
    use sha2::Digest;
    let bytes = b"%PDF-1.7";
    let sha256: String = sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let tus = Arc::new(Tus { calls: Default::default(), sha256, here: true });
    let (_listener, chat, mut peer) = online_with(tus.clone());
    let key = chat.upload_file(&file_on_disk(bytes));
    assert_eq!(upload_status(&chat, key), Some(UploadStatus::Uploading));
    wait_for(&chat, "processing", |chat| upload_status(chat, key) == Some(UploadStatus::Processing));
    let calls = tus.calls.lock().unwrap().clone();
    let (method, url, headers) = &calls[0];
    assert_eq!(method, "POST");
    assert!(url.ends_with("/api/uploads"), "{url}");
    let header = |name: &str| headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
    assert_eq!(header("authorization").as_deref(), Some("Bearer device-token-1"));
    let window = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(WINDOW)
    };
    assert!(header("upload-metadata").unwrap().contains(&format!("window {window}")));
    assert_eq!(calls.iter().map(|(m, ..)| m.as_str()).collect::<Vec<_>>(), ["POST", "PATCH", "GET"]);
    peer.event(json!({"type": "file.progress", "fileId": "f9", "status": "ready", "done": 1, "total": 1}));
    wait_for(&chat, "ready", |chat| upload_status(chat, key) == Some(UploadStatus::Ready("f9".into())));
}

#[test]
fn a_pi_core_without_device_uploads_gets_the_file_on_the_chat_socket() {
    let tus = Arc::new(Tus { calls: Default::default(), sha256: String::new(), here: false });
    let (_listener, chat, mut peer) = online_with(tus);
    let key = chat.upload_file(&file_on_disk(&[1, 2, 3]));
    let request = peer.expect(&chat, "files.upload");
    assert_eq!(request["params"]["data"], "AQID");
    assert_eq!(request["params"]["name"], "Mat bang.pdf");
    // On the socket now: a dropped connection fails it as any socket upload.
    assert_eq!(upload_status(&chat, key), Some(UploadStatus::Uploading));
}

#[test]
fn a_failed_extraction_fails_the_upload() {
    let (_listener, chat, mut peer) = online();
    let key = uploaded(&chat, &mut peer, "pending");
    wait_for(&chat, "processing", |chat| upload_status(chat, key) == Some(UploadStatus::Processing));
    peer.event(json!({"type": "file.progress", "fileId": "f1", "status": "failed", "done": 1, "total": 1, "error": "bad scan"}));
    wait_for(&chat, "failed", |chat| upload_status(chat, key) == Some(UploadStatus::Failed("bad scan".into())));
}

#[test]
fn an_old_pi_core_without_files_upload_is_unsupported() {
    let (_listener, chat, mut peer) = online();
    let key = chat.upload("a.png", Arc::from(vec![1u8, 2, 3]));
    let request = peer.expect(&chat, "files.upload");
    peer.fail(&request, "not_found", "Unknown method: files.upload");
    wait_for(&chat, "unsupported", |chat| upload_status(chat, key) == Some(UploadStatus::Unsupported));
}

#[test]
fn an_upload_over_50_mib_fails_without_a_request() {
    let (_listener, chat, mut peer) = online();
    let key = chat.upload("big.pdf", Arc::from(vec![0u8; 50 * 1024 * 1024 + 1]));
    assert_eq!(upload_status(&chat, key), Some(UploadStatus::Failed("Tệp lớn hơn 50 MB.".into())));
    assert!(peer.next_within(&chat, Duration::from_millis(200)).is_none(), "a request went out");
}

#[test]
fn file_progress_is_handled_with_no_chat_open() {
    let (_listener, chat, mut peer) = online();
    assert!(chat.current().is_none());
    let key = uploaded(&chat, &mut peer, "pending");
    wait_for(&chat, "processing", |chat| upload_status(chat, key) == Some(UploadStatus::Processing));
    peer.event(json!({"type": "file.progress", "fileId": "f1", "status": "ready", "done": 1, "total": 1}));
    wait_for(&chat, "ready", |chat| upload_status(chat, key) == Some(UploadStatus::Ready("f1".into())));
}

#[test]
fn send_with_files_puts_them_in_attachments() {
    let (_listener, chat, mut peer) = online();
    let key = uploaded(&chat, &mut peer, "ready");
    wait_for(&chat, "ready", |chat| upload_status(chat, key) == Some(UploadStatus::Ready("f1".into())));
    chat.send("", None, &["f1".to_owned()]);
    let run = peer.expect(&chat, "agent.run");
    assert_eq!(run["params"]["attachments"], json!(["f1"]));
    assert_eq!(run["params"]["text"], "");
    let last = messages(&chat).last().cloned();
    assert!(matches!(&last, Some(ChatMessage::File { id, name, .. }) if id == "f1" && name == "a.png"), "{last:?}");
}

/// The `details` of a `form_request` that sent the drawing-start form, with one field of type `kind`.
fn form_details(kind: &str) -> Value {
    json!({
        "instanceId": "i1",
        "form": {"id": "F-CAD-DRAWING-START", "version": 2, "title": "Thông tin bản vẽ"},
        "checkpoint": "START_DRAWING",
        "fields": [{"id": "cad.scale", "label": "Tỷ lệ bản vẽ", "type": kind, "options": [{"value": "1:100", "label": "1:100"}],
                    "why": "AI dùng tỷ lệ…", "allowUnknown": true, "allowNotApplicable": false, "required": true}],
        "known": {}
    })
}

fn drawing_start_card(submitted: Option<&str>) -> FormCard {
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

/// A history whose assistant asked with `form_request` and got `details`, then `after`.
fn form_history(details: Value, after: Vec<Value>) -> Value {
    let mut messages = vec![
        json!({"role": "user", "content": "Vẽ mặt bằng", "attachments": []}),
        json!({"role": "assistant", "content": [{"type": "toolCall", "id": "fr1", "name": "form_request", "arguments": {"formId": "F-CAD-DRAWING-START"}}]}),
        json!({"role": "toolResult", "toolCallId": "fr1", "toolName": "form_request", "content": [{"type": "text", "text": "Đã gửi biểu mẫu."}],
               "isError": false, "details": details}),
    ];
    messages.extend(after);
    Value::Array(messages)
}

const ANSWER: &str = "Đã điền Thông tin bản vẽ:\n- Tỷ lệ bản vẽ: 1:100";

#[test]
fn a_form_request_result_becomes_a_form_card() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "c1", form_history(form_details("enum"), Vec::new()), Value::Null);
    assert_eq!(messages(&chat), [ChatMessage::User("Vẽ mặt bằng".into()), ChatMessage::Form(drawing_start_card(None))]);
    let mut known = form_details("grid");
    known["known"] = json!({
        "g": {"value": {"x": [6000], "y": [4500]}, "status": "USER_CONFIRMED", "source": {}},
        "u": {"value": null, "status": "UNKNOWN", "source": {}}
    });
    let card = super::frames::form_card(&known).unwrap();
    assert_eq!(card.known, [("g".to_owned(), r#"{"x":[6000],"y":[4500]}"#.to_owned())], "the value as compact JSON; none for an unknown fact");
}

#[test]
fn a_live_tool_end_with_form_details_becomes_a_card() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "c1", json!([]), active_run("r1", ""));
    peer.event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "fr1", "toolName": "form_request"}));
    wait_for(&chat, "the tool", |chat| messages(chat).len() == 1);
    peer.event(json!({"type": "tool.end", "runId": "r1", "toolCallId": "fr1", "toolName": "form_request", "isError": false, "details": form_details("enum")}));
    wait_for(&chat, "the card", |chat| matches!(messages(chat).last(), Some(ChatMessage::Form(_))));
    assert_eq!(messages(&chat), [ChatMessage::Form(drawing_start_card(None))]);
}

#[test]
fn a_card_with_an_unknown_field_type_stays_a_tool_row() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "c1", form_history(form_details("color"), Vec::new()), Value::Null);
    let shown = messages(&chat);
    assert!(matches!(shown.last(), Some(ChatMessage::Tool { name, .. }) if name == "form_request"), "{shown:?}");
}

#[test]
fn a_later_answer_marks_the_card_submitted() {
    let (_listener, chat, mut peer) = online();
    let answered = vec![json!({"role": "user", "content": ANSWER, "attachments": []})];
    open(&chat, &mut peer, "c1", form_history(form_details("enum"), answered), Value::Null);
    assert_eq!(messages(&chat)[1], ChatMessage::Form(drawing_start_card(Some(ANSWER))));
    // Asked again before the answer: the first card was left unanswered.
    let asked_again = vec![
        json!({"role": "assistant", "content": [{"type": "toolCall", "id": "fr2", "name": "form_request", "arguments": {}}]}),
        json!({"role": "toolResult", "toolCallId": "fr2", "toolName": "form_request", "content": [], "isError": false, "details": form_details("enum")}),
        json!({"role": "user", "content": ANSWER, "attachments": []}),
    ];
    open(&chat, &mut peer, "c2", form_history(form_details("enum"), asked_again), Value::Null);
    let cards: Vec<Option<String>> =
        messages(&chat).into_iter().filter_map(|message| if let ChatMessage::Form(card) = message { Some(card.submitted) } else { None }).collect();
    assert_eq!(cards, [None, Some(ANSWER.to_owned())]);
}

/// Chat `c1` open with the drawing-start card, then `forms.submit` asked for it.
fn submitted_form(chat: &DesktopAssistant, peer: &mut Peer) -> Value {
    open(chat, peer, "c1", form_history(form_details("enum"), Vec::new()), Value::Null);
    let values = json!({"cad.scale": {"status": "USER_CONFIRMED", "value": "1:100"}});
    chat.submit_form("i1", values.clone());
    assert_eq!(chat.form_state("i1"), FormState::Sending);
    let request = peer.expect(chat, "forms.submit");
    assert_eq!(request["params"], json!({"instanceId": "i1", "values": values}));
    request
}

#[test]
fn submit_form_sends_forms_submit_and_shows_the_answer() {
    let (_listener, chat, mut peer) = online();
    let request = submitted_form(&chat, &mut peer);
    peer.reply(&request, json!({"status": "submitted", "instanceId": "i1", "message": ANSWER, "runId": "r9", "sessionId": "c1", "steered": false}));
    wait_for(&chat, "submitted", |chat| chat.form_state("i1") == FormState::Submitted);
    let conversation = chat.current().unwrap();
    assert_eq!(conversation.messages.last(), Some(&ChatMessage::User(ANSWER.into())));
    assert_eq!(conversation.messages[1], ChatMessage::Form(drawing_start_card(Some(ANSWER))));
    assert!(conversation.running);
    peer.event(json!({"type": "text.delta", "runId": "r9", "delta": "Đã nhận."}));
    wait_for(&chat, "the reply", |chat| chat.current().unwrap().streaming.as_deref() == Some("Đã nhận."));
}

#[test]
fn invalid_answers_come_back_per_field() {
    let (_listener, chat, mut peer) = online();
    let request = submitted_form(&chat, &mut peer);
    peer.reply(
        &request,
        json!({"status": "invalid", "fieldErrors": [{"field": "cad.scale", "code": "missing", "message": "Chưa trả lời trường này."}]}),
    );
    wait_for(&chat, "invalid", |chat| chat.form_state("i1") != FormState::Sending);
    assert_eq!(chat.form_state("i1"), FormState::Invalid(vec![("cad.scale".into(), "Chưa trả lời trường này.".into())]));
    assert!(!chat.current().unwrap().running);
}

#[test]
fn a_form_answered_elsewhere_is_closed() {
    let (_listener, chat, mut peer) = online();
    let request = submitted_form(&chat, &mut peer);
    peer.fail(&request, "form_not_pending", "Biểu mẫu này đã được gửi hoặc đã hủy.");
    wait_for(&chat, "closed", |chat| chat.form_state("i1") != FormState::Sending);
    assert_eq!(chat.form_state("i1"), FormState::Failed("Biểu mẫu này đã được gửi hoặc đã hủy.".into()));
    assert_eq!(messages(&chat)[1], ChatMessage::Form(drawing_start_card(Some(""))), "the card closes");
}

#[test]
fn an_old_pi_core_without_forms_submit_says_to_use_the_web() {
    let (_listener, chat, mut peer) = online();
    let request = submitted_form(&chat, &mut peer);
    peer.fail(&request, "not_found", "Unknown method: forms.submit");
    wait_for(&chat, "failed", |chat| chat.form_state("i1") != FormState::Sending);
    assert_eq!(chat.form_state("i1"), FormState::Failed("Máy chủ pi-core chưa nhận biểu mẫu từ UbotCAD; điền trên web.".into()));
}

#[test]
fn a_deleted_form_says_it_is_not_found() {
    let (_listener, chat, mut peer) = online();
    let request = submitted_form(&chat, &mut peer);
    peer.fail(&request, "not_found", "Form not found");
    wait_for(&chat, "failed", |chat| chat.form_state("i1") != FormState::Sending);
    assert_eq!(chat.form_state("i1"), FormState::Failed("Không tìm thấy biểu mẫu này.".into()));
}

/// The delegate card the open chat ends with.
fn last_delegate(chat: &DesktopAssistant) -> Option<DelegateCard> {
    match messages(chat).last() {
        Some(ChatMessage::Delegate(card)) => Some(card.clone()),
        _ => None,
    }
}

fn delegate_event(index: u64, tool: &str, status: &str) -> Value {
    json!({"type": "delegate.event", "runId": "r1", "toolCallId": "t1", "index": index, "toolName": tool, "status": status})
}

#[test]
fn live_delegate_events_build_the_card() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    peer.event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "t1", "toolName": "delegate"}));
    wait_for(&chat, "the card", |chat| last_delegate(chat).is_some());
    assert_eq!(last_delegate(&chat).unwrap(), DelegateCard { call_id: "t1".into(), tasks: Vec::new() });
    peer.event(json!({"type": "delegate.started", "runId": "r1", "toolCallId": "t1", "index": 0, "agentName": "cad-drafter", "childSessionId": "x"}));
    peer.event(delegate_event(0, "cad_apply", "running"));
    peer.event(delegate_event(0, "cad_apply", "done"));
    wait_for(&chat, "the step", |chat| {
        last_delegate(chat)
            .is_some_and(|card| card.tasks.first().is_some_and(|task| task.steps.first().is_some_and(|step| step.1 == StepStatus::Done)))
    });
    let card = last_delegate(&chat).unwrap();
    assert_eq!(card.tasks.len(), 1);
    let task = &card.tasks[0];
    assert_eq!(task.agent, "cad-drafter");
    assert_eq!(task.status, DelegateStatus::Running);
    assert_eq!(task.steps, [("cad_apply".to_owned(), StepStatus::Done)]);
    assert!(task.started_ms.is_some());
}

#[test]
fn tool_end_details_set_status_and_elapsed() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    peer.event(json!({"type": "tool.start", "runId": "r1", "toolCallId": "t1", "toolName": "delegate"}));
    let details = json!([{"agent": "cad-drafter", "status": "partial", "reason": "quota", "answer": "T1 xong", "childSessionId": "x", "elapsedMs": 102000, "region": "T1"}]);
    peer.event(json!({"type": "tool.end", "runId": "r1", "toolCallId": "t1", "toolName": "delegate", "isError": false, "details": details}));
    wait_for(&chat, "the result", |chat| last_delegate(chat).is_some_and(|card| !card.tasks.is_empty()));
    let card = last_delegate(&chat).unwrap();
    assert_eq!(card.tasks.len(), 1, "{card:?}");
    let task = &card.tasks[0];
    assert_eq!(task.agent, "cad-drafter");
    assert_eq!(task.status, DelegateStatus::Partial(Some("quota".into())));
    assert_eq!(task.elapsed_ms, Some(102000));
    assert_eq!(task.answer, "T1 xong");
    assert_eq!(task.region.as_deref(), Some("T1"));
}

/// A history whose assistant delegated two tasks (call `d1`), with the result `details` when given.
fn delegate_history(details: Option<Value>) -> Value {
    let tasks = json!([
        {"agent": "cad-drafter", "task": "Vẽ T1", "region": {"id": "T1"}},
        {"agent": "qs", "task": "Bóc khối lượng"}
    ]);
    let mut messages = vec![
        json!({"role": "user", "content": "Giao việc", "attachments": []}),
        json!({"role": "assistant", "content": [{"type": "toolCall", "id": "d1", "name": "delegate", "arguments": {"tasks": tasks}}]}),
    ];
    if let Some(details) = details {
        messages.push(json!({"role": "toolResult", "toolCallId": "d1", "toolName": "delegate", "content": [{"type": "text", "text": "…"}],
                             "isError": false, "details": details}));
    }
    Value::Array(messages)
}

fn history_task(agent: &str, region: Option<&str>, status: DelegateStatus, elapsed_ms: Option<u64>, answer: &str) -> DelegateTask {
    DelegateTask {
        agent: agent.into(),
        region: region.map(str::to_owned),
        status,
        steps: Vec::new(),
        started_ms: None,
        elapsed_ms,
        answer: answer.into(),
    }
}

#[test]
fn history_delegate_becomes_a_card_with_final_statuses() {
    let (_listener, chat, mut peer) = online();
    let details = json!([
        {"agent": "cad-drafter", "status": "completed", "answer": "Đã vẽ T1", "childSessionId": "c1", "elapsedMs": 5000},
        {"agent": "qs", "status": "failed", "answer": "Không đọc được bản vẽ", "childSessionId": null}
    ]);
    open(&chat, &mut peer, "s1", delegate_history(Some(details)), Value::Null);
    assert_eq!(
        last_delegate(&chat).unwrap(),
        DelegateCard {
            call_id: "d1".into(),
            tasks: vec![
                history_task("cad-drafter", Some("T1"), DelegateStatus::Completed, Some(5000), "Đã vẽ T1"),
                history_task("qs", None, DelegateStatus::Failed, None, "Không đọc được bản vẽ"),
            ],
        }
    );
}

#[test]
fn a_delegate_without_a_result_in_history_is_running() {
    let (_listener, chat, mut peer) = online();
    let active = json!({"runId": "r1", "streamingText": "", "pendingApprovals": [], "runningToolCallIds": ["d1"]});
    open(&chat, &mut peer, "s1", delegate_history(None), active);
    let card = last_delegate(&chat).unwrap();
    let read: Vec<_> = card.tasks.iter().map(|task| (task.agent.as_str(), task.status.clone())).collect();
    assert_eq!(read, [("cad-drafter", DelegateStatus::Running), ("qs", DelegateStatus::Running)]);
    // No run going: the call never finished (as a tool row without a result).
    open(&chat, &mut peer, "s2", delegate_history(None), Value::Null);
    wait_for(&chat, "the attach", |chat| {
        last_delegate(chat).is_some_and(|card| card.tasks.iter().all(|task| task.status == DelegateStatus::Interrupted))
    });
}

#[test]
fn update_plan_stays_web_only() {
    let (_listener, chat, mut peer) = online();
    let messages_ = json!([{"role": "assistant", "content": [{"type": "toolCall", "id": "p1", "name": "update_plan", "arguments": {}}]}]);
    open(&chat, &mut peer, "s1", messages_, Value::Null);
    assert_eq!(messages(&chat), [ChatMessage::Unsupported]);
}

#[test]
fn search_sends_sessions_search_and_lists_hits() {
    let (_listener, chat, mut peer) = online();
    assert_eq!(chat.search_results(), None);
    chat.search("cầu thang");
    let request = peer.expect(&chat, "sessions.search");
    assert_eq!(request["params"], json!({"query": "cầu thang"}));
    assert_eq!(chat.search_results(), None, "none until answered");
    let hit = json!({"sessionId": "c2", "agentId": "a1", "title": "Nhà phố", "lastActiveAt": "2026-11-20T08:00:00.000Z",
        "snippet": {"text": "…cầu thang…", "highlights": []}, "channel": "web", "surface": "dm"});
    peer.reply(&request, json!({"results": [hit]}));
    wait_for(&chat, "the hits", |chat| chat.search_results().is_some());
    assert_eq!(chat.search_results(), Some(vec![SearchHit { id: "c2".into(), title: "Nhà phố".into(), snippet: "…cầu thang…".into() }]));
    chat.search("");
    assert_eq!(chat.search_results(), None, "an empty query clears the hits");
    assert!(peer.next_within(&chat, Duration::from_millis(200)).is_none(), "an empty query asks nothing");
}

#[test]
fn rename_sends_sessions_rename_then_refreshes_the_list() {
    let (_listener, chat, mut peer) = online();
    chat.rename_chat("c1", "Tầng 2");
    let rename = peer.expect(&chat, "sessions.rename");
    assert_eq!(rename["params"], json!({"sessionId": "c1", "title": "Tầng 2"}));
    peer.reply(&rename, json!({}));
    let list = peer.expect(&chat, "sessions.list");
    peer.reply(&list, json!({"sessions": [{"sessionId": "c1", "agentId": "a1", "title": "Tầng 2", "lastActiveAt": "2026-11-20T08:00:00.000Z"}]}));
    wait_for(&chat, "the renamed list", |chat| chat.chats().first().is_some_and(|row| row.title == "Tầng 2"));
}

#[test]
fn deleting_the_open_chat_opens_a_new_one() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "c1", json!([]), Value::Null);
    chat.delete_chat("c1");
    let delete = peer.expect(&chat, "sessions.delete");
    assert_eq!(delete["params"], json!({"sessionId": "c1"}));
    assert_eq!(chat.current().unwrap().id.as_deref(), Some("c1"), "the chat stays until pi-core has deleted it");
    peer.reply(&delete, json!({}));
    let list = peer.expect(&chat, "sessions.list");
    peer.reply(&list, json!({"sessions": []}));
    wait_for(&chat, "a new empty chat", |chat| chat.current().is_some_and(|open| open.id.is_none() && open.messages.is_empty()));
}

#[test]
fn run_end_error_is_shown_in_vietnamese() {
    let (_listener, chat, mut peer) = online();
    open(&chat, &mut peer, "s1", json!([]), active_run("r1", ""));
    peer.event(json!({"type": "run.end", "runId": "r1", "status": "error", "error": {"code": "internal", "message": "Internal server error"}}));
    wait_for(&chat, "the run's end", |chat| chat.current().is_some_and(|open| !open.running));
    assert_eq!(chat.current().unwrap().error.as_deref(), Some("pi-core gặp lỗi. Thử lại sau."));
}

#[test]
fn no_agent_text_is_vietnamese() {
    let (listener, server) = listen();
    let chat = DesktopAssistant::with_timing(egui::Context::default(), fast());
    chat.connect(&server, "device-token-1", WINDOW);
    let (mut peer, _) = Peer::accept(&listener);
    wait_for(&chat, "online", |chat| chat.state() == ChatLink::Online);
    for _ in 0..2 {
        let frame = peer.next_within(&chat, Duration::from_secs(10)).unwrap();
        match frame["method"].as_str().unwrap() {
            "sessions.list" => peer.reply(&frame, json!({"sessions": []})),
            "agents.cad" => peer.reply(&frame, json!({"agents": []})),
            other => panic!("unexpected start-up request {other}"),
        }
    }
    wait_for(&chat, "the agents", |chat| chat.agents().loaded);
    chat.send("x", None, &[]);
    assert_eq!(chat.current().unwrap().error.as_deref(), Some("Chưa có agent nào bật công cụ UbotCAD."));
}

const KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const KEY_2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const PATH_HASH: &str = "cccccccccccccccccccccccccccccccc";

/// A store online whose `sessions.list` answered `rows`, and whose agent `a1` is selected.
fn listed(rows: Value) -> super::store::Store {
    started(rows, json!({"projects": []}))
}

/// [`listed`], with `projects.cad` answered by `projects`: a payload, or `{"error": {code, message}}` for a refusal.
fn started(rows: Value, projects: Value) -> super::store::Store {
    started_with(json!({"agents": [{"id": "a1", "name": "CAD"}], "defaultId": "a1"}), rows, projects)
}

/// [`started`], with `agents.cad` answered by `agents`.
fn started_with(agents: Value, rows: Value, projects: Value) -> super::store::Store {
    let mut store = super::store::Store::new(true);
    store.connected();
    for frame in store.take_outbox() {
        let request: Value = serde_json::from_str(&frame).unwrap();
        let payload = match request["method"].as_str().unwrap() {
            "sessions.list" => json!({"sessions": rows}),
            "agents.cad" => agents.clone(),
            "projects.cad" => projects.clone(),
            other => panic!("unexpected start-up request {other}"),
        };
        let res = match payload.get("error") {
            Some(error) => json!({"type": "res", "id": request["id"], "ok": false, "error": error}),
            None => json!({"type": "res", "id": request["id"], "ok": true, "payload": payload}),
        };
        store.on_frame(super::frames::parse(&res.to_string()));
    }
    store
}

/// A drafter chat of drawing `key`.
fn row(id: &str, at: &str, key: &str, path_hash: Option<&str>) -> Value {
    json!({"sessionId": id, "agentId": "a1", "title": id, "lastActiveAt": at, "cadKind": "drafter",
           "cadDrawing": {"key": key, "pathHash": path_hash, "title": "Nhà A.dwg"}})
}

/// A chat of drawing `key` made before drafter chats: pi-core sends no `cadKind`.
fn old_row(id: &str, at: &str, key: &str) -> Value {
    let mut old = row(id, at, key, None);
    if let Some(fields) = old.as_object_mut() {
        fields.remove("cadKind");
    }
    old
}

fn tab_of(uid: u64, key: &str, path_hash: Option<&str>) -> super::store::TabRef {
    super::store::TabRef { uid, key: key.to_owned(), path_hash: path_hash.map(str::to_owned), title: "Nhà A.dwg".into() }
}

/// The methods of what the store wants sent, oldest first.
fn asked(store: &mut super::store::Store) -> Vec<String> {
    store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()["method"].as_str().unwrap_or_default().to_owned()).collect()
}

#[test]
fn sessions_list_rows_read_their_kind() {
    let rows = super::frames::chat_list(&json!({"sessions": [row("new", "", KEY, None), old_row("old", "", KEY)]}));
    let kinds: Vec<ChatKind> = rows.iter().map(|row| row.kind).collect();
    assert_eq!(kinds, [ChatKind::Drafter, ChatKind::Head], "a row without cadKind is an old chat");
}

#[test]
fn a_drawing_without_a_chat_shows_an_empty_chat() {
    let mut store = listed(json!([row("other", "2026-11-21T08:00:00Z", KEY_2, None)]));
    store.set_view(Some(tab_of(1, KEY, None)));
    let open = store.current(&std::collections::HashMap::new()).unwrap();
    assert!(open.id.is_none() && open.messages.is_empty(), "{open:?}");
    assert!(!asked(&mut store).iter().any(|method| method == "sessions.history"), "no chat is opened");
}

#[test]
fn an_old_chat_is_never_opened_as_the_drawings_chat() {
    let mut store = listed(json!([old_row("old", "2026-11-21T08:00:00Z", KEY)]));
    store.set_view(Some(tab_of(1, KEY, None)));
    let frames: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    assert!(!frames.iter().any(|frame| frame["method"] == "sessions.history"), "{frames:?}");
    // pi-core looks in every project, and may name the same old chat.
    let request = frames.iter().find(|frame| frame["method"] == "sessions.drawingChat").unwrap().clone();
    answer(&mut store, &request, json!({"session": old_row("old", "2026-11-21T08:00:00Z", KEY)}));
    assert_eq!(store.open_id(), None);
    assert!(store.current(&std::collections::HashMap::new()).unwrap().messages.is_empty());
}

#[test]
fn the_newest_drafter_chat_of_the_drawing_opens() {
    crate::install_io();
    let mut app = cadcraft_ui_egui::CadApp::new(cadcraft_engine::Session::new(), cadcraft_ui_egui::Services::default());
    app.session.new_drawing(true);
    let key = app.session.doc().unwrap().agent.key.clone().unwrap();
    let (_listener, chat, mut peer) = online();
    let rows = json!([
        row("older", "2026-11-20T08:00:00Z", &key, None),
        row("newer", "2026-11-21T08:00:00Z", &key, None),
        old_row("newest-old", "2026-11-22T08:00:00Z", &key)
    ]);
    chat.inner.borrow_mut().store = listed(rows);
    chat.update(&mut app, false);
    assert_eq!(chat.current().and_then(|open| open.id).as_deref(), Some("newer"));
    assert!(chat.chats().iter().filter(|row| row.this_drawing).count() == 3);
    let history = peer.expect(&chat, "sessions.history");
    assert_eq!(history["params"], json!({"sessionId": "newer"}));
}

#[test]
fn sessions_list_rows_keep_their_drawing() {
    let rows = super::frames::chat_list(&json!({"sessions": [
        {"sessionId": "c1", "agentId": "a1", "title": "Nhà A", "cadDrawing": {"key": KEY, "pathHash": null, "title": "Nhà A.dwg"}},
        {"sessionId": "c2", "agentId": "a1", "title": "Khác"}
    ]}));
    let drawing = rows[0].drawing.as_ref().unwrap();
    assert_eq!((drawing.key.as_str(), drawing.path_hash.as_deref(), drawing.title.as_str()), (KEY, None, "Nhà A.dwg"));
    assert_eq!(rows[1].drawing, None);
}

#[test]
fn the_newest_chat_of_the_drawing_is_picked() {
    let store = listed(json!([
        row("older", "2026-11-20T08:00:00Z", KEY, None),
        row("newer", "2026-11-21T08:00:00Z", KEY, None),
        row("other", "2026-11-22T08:00:00Z", KEY_2, None)
    ]));
    assert_eq!(store.chat_for_drawing(KEY, None), Some(("newer".to_owned(), None)));
    assert_eq!(store.chat_for_drawing("dddddddddddddddddddddddddddddddd", None), None);
}

#[test]
fn an_unsaved_key_is_matched_by_path() {
    let store = listed(json!([row("c1", "2026-11-20T08:00:00Z", KEY, Some(PATH_HASH))]));
    assert_eq!(store.chat_for_drawing(KEY_2, Some(PATH_HASH)), Some(("c1".to_owned(), Some(KEY.to_owned()))));
    assert_eq!(store.chat_for_drawing(KEY_2, None), None);
}

fn two_projects() -> Value {
    json!({"projects": [{"id": "p1", "name": "Nhà A", "owner": true, "roles": []}, {"id": "p2", "name": "Nhà B", "owner": false, "roles": ["drafter"]}]})
}

/// The requests the store wants sent for `method`, oldest first.
fn sent(store: &mut super::store::Store, method: &str) -> Vec<Value> {
    store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).filter(|frame| frame["method"] == method).collect()
}

#[test]
fn connected_asks_for_cad_projects() {
    let mut store = super::store::Store::new(true);
    store.connected();
    let asked = sent(&mut store, "projects.cad");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["params"], json!({}));
}

#[test]
fn a_new_chat_in_a_project_sends_its_project_id() {
    let mut store = started(json!([]), two_projects());
    store.select_project(Some("p1"));
    store.take_outbox();
    store.send("vẽ", "k1".into(), None, &[]);
    let run = sent(&mut store, "agent.run");
    assert_eq!(run[0]["params"]["projectId"], "p1", "{}", run[0]);
}

#[test]
fn without_a_project_agent_run_has_no_project_id() {
    let mut store = started(json!([]), two_projects());
    store.send("vẽ", "k1".into(), None, &[]);
    let run = sent(&mut store, "agent.run");
    assert_eq!(run[0]["params"].get("projectId"), None, "{}", run[0]);
}

#[test]
fn selecting_a_project_lists_its_chats() {
    let mut store = started(json!([]), two_projects());
    store.select_project(Some("p1"));
    let list = sent(&mut store, "sessions.list");
    assert_eq!(list[0]["params"], json!({"projectId": "p1"}));
    store.select_project(None);
    let list = sent(&mut store, "sessions.list");
    assert_eq!(list[0]["params"], json!({}));
}

const GID_A: &str = "11111111-1111-4111-8111-111111111111";
const GID_B: &str = "22222222-2222-4222-8222-222222222222";

fn ubotbuild_projects() -> Value {
    json!({"source": "ubotbuild", "projects": [{"id": GID_A, "name": "Nhà A", "owner": false, "roles": []},
                                               {"id": GID_B, "name": "Nhà B", "owner": false, "roles": []}]})
}

#[test]
fn a_ubotbuild_project_goes_with_every_message_as_context_never_as_project_id() {
    let mut store = started(json!([]), ubotbuild_projects());
    store.select_project(Some(GID_A));
    assert!(sent(&mut store, "sessions.list").is_empty(), "a UbotBuild project does not filter the chat list");
    store.send("vẽ", "k1".into(), None, &[]);
    let run = sent(&mut store, "agent.run");
    assert_eq!(run[0]["params"].get("projectId"), None, "{}", run[0]);
    assert_eq!(run[0]["params"]["context"], json!({"product_id": "ubotcad", "object_type": "project", "object_id": GID_A}));
    assert!(!store.projects().locked, "the picker never locks on a UbotBuild project");
}

#[test]
fn each_drawing_brings_back_its_ubotbuild_project() {
    let mut store = started(json!([]), ubotbuild_projects());
    store.set_view(Some(tab_of(1, KEY, None)));
    store.select_project(Some(GID_A));
    store.set_view(Some(tab_of(2, KEY_2, None)));
    store.select_project(Some(GID_B));
    store.set_view(Some(tab_of(1, KEY, None)));
    assert_eq!(store.projects().selected.as_deref(), Some(GID_A));
    store.set_view(Some(tab_of(2, KEY_2, None)));
    assert_eq!(store.projects().selected.as_deref(), Some(GID_B));
}

#[test]
fn an_unknown_projects_method_hides_the_picker() {
    let store = started(json!([]), json!({"error": {"code": "not_found", "message": "Unknown method: projects.cad"}}));
    let projects = store.projects();
    assert!(!projects.available);
    assert!(projects.loaded);
}

#[test]
fn one_agent_is_used_without_a_picker_and_two_show_it() {
    let one = started_with(json!({"agents": [{"id": "pi-cad", "name": "Pi CAD"}], "defaultId": "pi-cad"}), json!([]), json!({"projects": []}));
    let agents = one.agents();
    assert_eq!(agents.selected.as_deref(), Some("pi-cad"));
    assert!(!agents.shows_picker());
    let both = json!({"agents": [{"id": "a1", "name": "Kiến trúc"}, {"id": "a2", "name": "Kết cấu"}], "defaultId": "a2"});
    let two = started_with(both, json!([]), json!({"projects": []}));
    assert!(two.agents().shows_picker());
    assert_eq!(two.agents().selected.as_deref(), Some("a2"));
}

#[test]
fn a_new_chat_runs_on_the_single_agent() {
    let mut store = started_with(json!({"agents": [{"id": "pi-cad", "name": "Pi CAD"}], "defaultId": "pi-cad"}), json!([]), json!({"projects": []}));
    store.send("vẽ", "k1".into(), None, &[]);
    let run = sent(&mut store, "agent.run");
    assert_eq!(run[0]["params"]["agentId"], "pi-cad", "{}", run[0]);
}

#[test]
fn an_existing_chat_keeps_its_own_agent_when_one_agent_is_listed() {
    let rows = json!([{"sessionId": "c1", "agentId": "old-agent", "title": "c1", "lastActiveAt": "2026-11-21T08:00:00Z", "cadKind": "drafter"}]);
    let mut store = started_with(json!({"agents": [{"id": "pi-cad", "name": "Pi CAD"}], "defaultId": "pi-cad"}), rows, json!({"projects": []}));
    store.open_chat(Some("c1"));
    store.take_outbox();
    store.send("thêm cột", "k1".into(), None, &[]);
    let run = sent(&mut store, "agent.run");
    assert_eq!(run[0]["params"]["agentId"], "old-agent", "{}", run[0]);
    assert_eq!(run[0]["params"]["sessionId"], "c1");
}

#[test]
fn no_projects_hide_the_picker_and_listed_projects_show_it() {
    let none = started(json!([]), json!({"projects": []}));
    let projects = none.projects();
    assert!(projects.loaded);
    assert!(!projects.available, "a server that picks the panel's agent lists no projects");
    assert!(started(json!([]), two_projects()).projects().available, "an older server's projects keep the picker");
}

#[test]
fn save_version_shows_only_for_a_chat_in_a_project() {
    assert!(opened(Some("p1")).projects().shows_save_version());
    assert!(!opened(None).projects().shows_save_version());
    let mut fresh = started(json!([]), two_projects());
    fresh.select_project(Some("p1"));
    assert!(!fresh.projects().shows_save_version(), "a new chat is not bound to its project yet");
    let rows = json!([{"sessionId": "c1", "agentId": "a1", "title": "c1", "lastActiveAt": "2026-11-21T08:00:00Z", "projectId": "p1"}]);
    let mut no_projects = started(rows, json!({"projects": []}));
    no_projects.open_chat(Some("c1"));
    assert!(!no_projects.projects().shows_save_version(), "pi-core answers NO_PROJECT when it lists no projects");
}

#[test]
fn opening_a_chat_takes_its_project_and_locks_the_picker() {
    let rows = json!([{"sessionId": "c1", "agentId": "a1", "title": "c1", "lastActiveAt": "2026-11-21T08:00:00Z", "projectId": "p2"}]);
    let mut store = started(rows, two_projects());
    store.open_chat(Some("c1"));
    let projects = store.projects();
    assert_eq!(projects.selected.as_deref(), Some("p2"));
    assert!(projects.locked);
    store.open_chat(None);
    assert!(!store.projects().locked);
}

#[test]
fn a_running_chat_keeps_its_session_on_the_next_message() {
    let mut store = started(json!([]), two_projects());
    store.select_project(Some("p1"));
    store.send("vẽ", "k1".into(), None, &[]);
    let first = sent(&mut store, "agent.run");
    let res = json!({"type": "res", "id": first[0]["id"], "ok": true, "payload": {"runId": "r1", "sessionId": "s1"}});
    store.on_frame(super::frames::parse(&res.to_string()));
    store.send("thêm cột", "k2".into(), None, &[]);
    assert!(sent(&mut store, "agent.run").is_empty(), "it waits for the first run's end");
    let end = json!({"type": "run.end", "runId": "r1", "status": "completed", "text": "Xong."});
    store.on_frame(super::frames::Incoming::Event { name: "run.end".into(), payload: end });
    let history = sent(&mut store, "sessions.history").remove(0);
    let messages =
        json!([{"role": "user", "content": "vẽ", "attachments": []}, {"role": "assistant", "content": [{"type": "text", "text": "Xong."}]}]);
    answer(&mut store, &history, json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": messages}));
    let second = sent(&mut store, "agent.run");
    assert_eq!(second[0]["params"]["sessionId"], "s1");
    assert_eq!(second[0]["params"].get("projectId"), None, "{}", second[0]);
}

/// A store with chat `c1` open; `project` is its project.
fn opened(project: Option<&str>) -> super::store::Store {
    let rows = json!([{"sessionId": "c1", "agentId": "a1", "title": "c1", "lastActiveAt": "2026-11-21T08:00:00Z", "projectId": project}]);
    let mut store = started(rows, two_projects());
    store.open_chat(Some("c1"));
    store.take_outbox();
    store
}

/// Answers `request` with `payload`, or with `{"error": {code, message}}` as a refusal.
fn answer(store: &mut super::store::Store, request: &Value, payload: Value) {
    let res = match payload.get("error") {
        Some(error) => json!({"type": "res", "id": request["id"], "ok": false, "error": error}),
        None => json!({"type": "res", "id": request["id"], "ok": true, "payload": payload}),
    };
    store.on_frame(super::frames::parse(&res.to_string()));
}

fn shown(store: &super::store::Store) -> Vec<ChatMessage> {
    store.current(&std::collections::HashMap::new()).map(|chat| chat.messages).unwrap_or_default()
}

#[test]
fn save_version_sends_drafts_save_for_the_open_chat() {
    let mut store = opened(Some("p1"));
    assert!(store.can_save_version());
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    assert_eq!(save.len(), 1);
    assert_eq!(save[0]["params"], json!({"sessionId": "c1"}));
}

#[test]
fn save_version_is_not_offered_without_a_project() {
    let store = opened(None);
    assert!(!store.can_save_version());
}

#[test]
fn a_saved_version_shows_one_row() {
    let mut store = opened(Some("p1"));
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    let reply = json!({"fileId": "f1", "path": "ban-ve/MB-T2.dwg", "revision": 4, "checks": {"errors": 0, "warnings": 2}, "deep": "queued"});
    answer(&mut store, &save[0], reply);
    assert_eq!(
        shown(&store),
        [ChatMessage::Assistant("Đã lưu ban-ve/MB-T2.dwg phiên bản 4 · kiểm nhanh: 0 lỗi, 2 cảnh báo · kiểm theo tiêu chuẩn: đang chạy".into())]
    );
}

#[test]
fn a_refused_save_shows_its_reason() {
    let mut store = opened(Some("p1"));
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    answer(&mut store, &save[0], json!({"error": {"code": "bad_request", "message": "NO_PROJECT: the chat is not in a project."}}));
    assert_eq!(shown(&store), [ChatMessage::Assistant("Chat chưa gắn dự án.".into())]);
}

/// Chat `c1` open while the picker lists UbotBuild projects and none is chosen yet.
fn opened_on_ubotbuild() -> super::store::Store {
    let rows = json!([{"sessionId": "c1", "agentId": "a1", "title": "c1", "lastActiveAt": "2026-11-21T08:00:00Z"}]);
    let mut store = started(rows, ubotbuild_projects());
    store.open_chat(Some("c1"));
    store.take_outbox();
    store
}

#[test]
fn a_chat_on_a_ubotbuild_project_saves_into_its_cde() {
    let mut store = opened_on_ubotbuild();
    assert!(!store.can_save_version(), "no project is chosen yet");
    store.select_project(Some(GID_A));
    assert!(store.projects().shows_save_version());
    assert!(store.can_save_version());
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    assert_eq!(save[0]["params"], json!({"sessionId": "c1"}));
    let reply = json!({"ref": format!("{GID_A}:12"), "code": "KT-01", "revision": "P03", "url": null, "title": "MB tầng 2",
                       "projectTitle": "Nhà A", "unchanged": false, "checks": {"errors": 1, "warnings": 0}});
    answer(&mut store, &save[0], reply);
    assert_eq!(
        shown(&store),
        [ChatMessage::Assistant("Đã lưu lên CDE dự án «Nhà A» (vùng WIP): MB tầng 2 (KT-01) phiên bản P03 · kiểm nhanh: 1 lỗi, 0 cảnh báo".into())]
    );
}

#[test]
fn an_unchanged_cde_save_says_so_and_a_refused_one_gives_ubotbuilds_reason() {
    let mut store = opened_on_ubotbuild();
    store.select_project(Some(GID_A));
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    let reply = json!({"ref": format!("{GID_A}:12"), "code": "KT-01", "revision": "P03", "url": null, "title": "MB tầng 2",
                       "projectTitle": "Nhà A", "unchanged": true, "checks": {"errors": 0, "warnings": 0}});
    answer(&mut store, &save[0], reply);
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    answer(&mut store, &save[0], json!({"error": {"code": "bad_request", "message": "CDE_REFUSED: UBB_FORBIDDEN: no access"}}));
    assert_eq!(
        shown(&store),
        [
            ChatMessage::Assistant("Bản vẽ chưa đổi so với lần lưu trước lên CDE dự án «Nhà A»: MB tầng 2 (KT-01) phiên bản P03".into()),
            ChatMessage::Assistant("UbotBuild không nhận bản lưu: UBB_FORBIDDEN: no access".into()),
        ]
    );
}

#[test]
fn an_old_gateway_hides_save_version() {
    let mut store = opened(Some("p1"));
    store.save_version();
    let save = sent(&mut store, "drafts.save");
    answer(&mut store, &save[0], json!({"error": {"code": "not_found", "message": "Unknown method: drafts.save"}}));
    assert!(!store.can_save_version());
    store.lost();
    store.connected();
    assert!(store.can_save_version(), "the next connection may reach a newer gateway");
}

/// The methods of every request the app sends within `wait`.
fn methods_within(chat: &DesktopAssistant, peer: &mut Peer, wait: Duration) -> Vec<String> {
    let mut methods = Vec::new();
    while let Some(frame) = peer.next_within(chat, wait) {
        methods.push(frame["method"].as_str().unwrap_or_default().to_owned());
    }
    methods
}

#[test]
fn pi_core_is_asked_for_the_drawing_chat_only_when_the_list_has_none() {
    crate::install_io();
    let mut app = cadcraft_ui_egui::CadApp::new(cadcraft_engine::Session::new(), cadcraft_ui_egui::Services::default());
    app.session.new_drawing(true);
    let key = app.session.doc().unwrap().agent.key.clone().unwrap();
    let (_listener, chat, mut peer) = online();
    chat.inner.borrow_mut().store = listed(json!([row("mine", "2026-11-21T08:00:00Z", &key, None)]));
    chat.update(&mut app, false);
    let asked = methods_within(&chat, &mut peer, Duration::from_millis(300));
    assert!(!asked.iter().any(|method| method == "sessions.drawingChat"), "{asked:?}");
    let (_listener, chat, mut peer) = online();
    chat.inner.borrow_mut().store = listed(json!([row("other", "2026-11-21T08:00:00Z", KEY_2, None)]));
    chat.update(&mut app, false);
    let request = peer.expect(&chat, "sessions.drawingChat");
    assert_eq!(request["params"], json!({"key": key}));
}

/// A store with no chat of drawing `KEY` in its list, and the `sessions.drawingChat` it sent for it.
fn asked_drawing_chat(path_hash: Option<&str>) -> (super::store::Store, Value) {
    let mut store = started(json!([]), two_projects());
    store.set_view(Some(tab_of(1, KEY, path_hash)));
    let request = sent(&mut store, "sessions.drawingChat").remove(0);
    (store, request)
}

#[test]
fn a_drawing_chat_of_another_project_opens_with_its_project() {
    let (mut store, request) = asked_drawing_chat(Some(PATH_HASH));
    assert_eq!(request["params"], json!({"key": KEY, "pathHash": PATH_HASH}));
    let mut found = row("far", "2026-11-21T08:00:00Z", KEY, None);
    found["projectId"] = json!("p2");
    answer(&mut store, &request, json!({"session": found}));
    assert_eq!(store.open_id(), Some("far"));
    assert_eq!(store.projects().selected.as_deref(), Some("p2"));
    let drawing_chats: Vec<String> = store.chats().into_iter().filter(|chat| chat.this_drawing).map(|chat| chat.id).collect();
    assert_eq!(drawing_chats, ["far"], "listed under the drawing in view before its project's list arrives");
    let asked: Vec<Value> = store.take_outbox().iter().map(|frame| serde_json::from_str::<Value>(frame).unwrap()).collect();
    let find = |method: &str| asked.iter().find(|frame| frame["method"] == method).unwrap_or_else(|| panic!("no {method}: {asked:?}")).clone();
    assert_eq!(find("sessions.history")["params"], json!({"sessionId": "far"}));
    let list = find("sessions.list");
    assert_eq!(list["params"], json!({"projectId": "p2"}));
    answer(&mut store, &list, json!({"sessions": [found, row("near", "2026-11-20T08:00:00Z", KEY_2, None)]}));
    let shown: Vec<(String, bool)> = store.chats().into_iter().map(|chat| (chat.id, chat.this_drawing)).collect();
    assert_eq!(shown, [("far".to_owned(), true), ("near".to_owned(), false)]);
}

#[test]
fn a_drawing_chat_outside_any_project_clears_the_project() {
    let mut store = started(json!([]), two_projects());
    store.select_project(Some("p1"));
    store.set_view(Some(tab_of(1, KEY, None)));
    let request = sent(&mut store, "sessions.drawingChat").remove(0);
    answer(&mut store, &request, json!({"session": row("loose", "2026-11-21T08:00:00Z", KEY, None)}));
    assert_eq!(store.open_id(), Some("loose"));
    assert_eq!(store.projects().selected, None);
}

#[test]
fn a_drawing_chat_answered_after_the_tab_changed_opens_in_its_tab() {
    let (mut store, request) = asked_drawing_chat(None);
    store.set_view(Some(tab_of(2, KEY_2, None)));
    answer(&mut store, &request, json!({"session": row("far", "2026-11-21T08:00:00Z", KEY, None)}));
    assert_eq!(store.open_id(), None, "the tab in view keeps its own chat");
    store.set_view(Some(tab_of(1, KEY, None)));
    assert_eq!(store.open_id(), Some("far"));
}

#[test]
fn no_drawing_chat_or_an_old_server_leaves_the_panel_as_it_was() {
    for reply in [json!({"session": null}), json!({"error": {"code": "not_found", "message": "Unknown method: sessions.drawingChat"}})] {
        let (mut store, request) = asked_drawing_chat(None);
        answer(&mut store, &request, reply.clone());
        let open = store.current(&std::collections::HashMap::new()).unwrap();
        assert!(open.id.is_none() && open.messages.is_empty(), "{reply}");
        assert_eq!(store.projects().selected, None, "{reply}");
        assert!(store.chats().is_empty(), "{reply}");
        assert!(store.take_outbox().is_empty(), "{reply}");
    }
}

#[test]
fn opening_the_history_lists_the_chats_again() {
    let (_listener, chat, mut peer) = online();
    let summary = |id: &str, at: &str| json!({"sessionId": id, "agentId": "a1", "title": id, "lastActiveAt": at});
    chat.reload_chats();
    let first = peer.expect(&chat, "sessions.list");
    assert_eq!(first["params"], json!({}));
    peer.reply(&first, json!({"sessions": [summary("c1", "2026-11-21T08:00:00Z")]}));
    wait_for(&chat, "the first list", |chat| chat.chats().len() == 1);
    chat.reload_chats();
    let second = peer.expect(&chat, "sessions.list");
    assert_eq!(chat.chats().len(), 1, "the shown list stays until the answer");
    peer.reply(&second, json!({"sessions": [summary("c2", "2026-11-22T08:00:00Z"), summary("c1", "2026-11-21T08:00:00Z")]}));
    wait_for(&chat, "the second list", |chat| chat.chats().len() == 2);
    assert_eq!(chat.chats().iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["c2", "c1"]);
}

/// Two drafter turns: "Vẽ tường", answered at seq 3 after a `cad_apply` call, and "Thêm cửa", answered at seq 5.
fn two_turns() -> Value {
    json!([
        {"role": "user", "seq": 0, "content": "Vẽ tường", "attachments": []},
        {"role": "assistant", "seq": 1, "content": [{"type": "toolCall", "id": "t1", "name": "cad_apply", "arguments": {}}]},
        {"role": "toolResult", "toolCallId": "t1", "toolName": "cad_apply", "content": [{"type": "text", "text": "ok"}], "isError": false},
        {"role": "assistant", "seq": 3, "content": [{"type": "text", "text": "Đã vẽ tường."}]},
        {"role": "user", "seq": 4, "content": "Thêm cửa", "attachments": []},
        {"role": "assistant", "seq": 5, "content": [{"type": "text", "text": "Đã thêm cửa."}]}
    ])
}

/// The first turn's items, up to its answer.
fn first_turn() -> Vec<ChatMessage> {
    vec![
        ChatMessage::User("Vẽ tường".into()),
        ChatMessage::Tool { name: "cad_apply".into(), drawing_title: None, ok: Some(true), detail: "ok".into() },
        ChatMessage::Assistant("Đã vẽ tường.".into()),
    ]
}

fn ledger_json() -> Value {
    json!({"writes": [{"tool": "cad_apply", "ok": true}, {"tool": "cad_execute", "ok": false, "refusal": "DRAWING_CLOSED: this chat's drawing"}],
           "checks": [{"status": "not_checked", "checked": 0, "scope": "vùng vừa vẽ"}],
           "wroteAfterLastCheck": true, "independent": "started"})
}

fn ledger() -> Ledger {
    Ledger {
        writes: vec![
            LedgerWrite { tool: "cad_apply".into(), ok: true, refusal: None },
            LedgerWrite { tool: "cad_execute".into(), ok: false, refusal: Some("DRAWING_CLOSED: this chat's drawing".into()) },
        ],
        checks: vec![LedgerCheck { status: LedgerCheckStatus::NotChecked, checked: 0, scope: "vùng vừa vẽ".into() }],
        wrote_after_last_check: true,
        independent: IndependentCheck::Started,
    }
}

fn check_row(verdict: &str, requirement: &str) -> Value {
    json!({"requirement": requirement, "verdict": verdict, "evidence": format!("Bằng chứng: {requirement}")})
}

fn shown_row(verdict: Verdict, requirement: &str) -> CheckRow {
    CheckRow { verdict, requirement: requirement.into(), evidence: format!("Bằng chứng: {requirement}"), at: None }
}

fn report(id: &str, status: CheckStatus, rows: Vec<CheckRow>) -> CheckReport {
    CheckReport { id: id.into(), status, stale: false, rows, fix_sent: false }
}

/// Drafter chat `s1` open on its drawing's tab, its history [`two_turns`] with the fields of `extra`.
fn drafter_open(extra: Value) -> super::store::Store {
    let mut store = listed(json!([row("s1", "2026-11-23T08:00:00Z", KEY, None)]));
    store.set_view(Some(tab_of(1, KEY, None)));
    let history = sent(&mut store, "sessions.history").remove(0);
    let mut payload = json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": two_turns()});
    for (key, value) in extra.as_object().into_iter().flatten() {
        payload[key] = value.clone();
    }
    answer(&mut store, &history, payload);
    let attach = sent(&mut store, "sessions.attach").remove(0);
    answer(&mut store, &attach, json!({"active": null}));
    store
}

fn check_event(store: &mut super::store::Store, payload: Value) {
    let frame = json!({"type": "event", "event": payload["type"], "payload": payload});
    store.on_frame(super::frames::parse(&frame.to_string()));
}

#[test]
fn history_places_a_ledger_after_its_answer() {
    let store = drafter_open(json!({"ledgers": [
        {"runId": "r1", "afterSeq": 3, "ledger": ledger_json()},
        // A run without an answer has nothing to follow; a malformed ledger is skipped.
        {"runId": "r0", "afterSeq": null, "ledger": ledger_json()},
        {"runId": "r2", "afterSeq": 5, "ledger": {"writes": "all", "checks": [], "wroteAfterLastCheck": false, "independent": "none"}}
    ]}));
    let mut expected = first_turn();
    expected.push(ChatMessage::Ledger(ledger()));
    expected.extend([ChatMessage::User("Thêm cửa".into()), ChatMessage::Assistant("Đã thêm cửa.".into())]);
    assert_eq!(shown(&store), expected);
}

#[test]
fn history_places_a_check_after_its_turn() {
    let store = drafter_open(json!({
        "cadAutoCheck": true,
        "ledgers": [{"runId": "r1", "afterSeq": 3, "ledger": ledger_json()}],
        "checks": [
            {"id": "k1", "afterSeq": 3, "status": "completed", "stale": false, "text": "…",
             "rows": [{"requirement": "Cửa D1 rộng 900", "verdict": "fail", "evidence": "Đo được 800", "at": [1200, 350.5]}]},
            {"id": "k2", "afterSeq": 5, "status": "failed", "stale": false, "rows": null, "text": "Kiểm tra độc lập không hoàn tất."},
            // A report with a row that cannot be read is no evidence: it shows as not completed.
            {"id": "k3", "afterSeq": 5, "status": "completed", "stale": false, "rows": [{"requirement": "", "verdict": "pass", "evidence": "x"}]},
            {"id": "k4", "afterSeq": 5, "status": "exploded", "stale": false, "rows": null},
            {"afterSeq": 5, "status": "running", "stale": false, "rows": null}
        ]
    }));
    let mut expected = first_turn();
    expected.push(ChatMessage::Ledger(ledger()));
    let at = Some("1200, 350.5".to_owned());
    let failed_row = CheckRow { verdict: Verdict::Fail, requirement: "Cửa D1 rộng 900".into(), evidence: "Đo được 800".into(), at };
    expected.push(ChatMessage::Check(report("k1", CheckStatus::Completed, vec![failed_row])));
    expected.extend([ChatMessage::User("Thêm cửa".into()), ChatMessage::Assistant("Đã thêm cửa.".into())]);
    expected.push(ChatMessage::Check(report("k2", CheckStatus::Failed, Vec::new())));
    expected.push(ChatMessage::Check(report("k3", CheckStatus::Failed, Vec::new())));
    let open = store.current(&std::collections::HashMap::new()).unwrap();
    assert_eq!(open.messages, expected);
    assert_eq!(open.auto_check, Some(true));
}

#[test]
fn cad_check_started_shows_a_running_card_and_cad_check_ended_fills_it() {
    let mut store = drafter_open(json!({"cadAutoCheck": true}));
    check_event(&mut store, json!({"type": "cad.check.started", "sessionId": "s1", "checkId": "k9"}));
    check_event(&mut store, json!({"type": "cad.check.started", "sessionId": "s-other", "checkId": "k8"}));
    assert_eq!(shown(&store).last(), Some(&ChatMessage::Check(report("k9", CheckStatus::Running, Vec::new()))));
    let rows = json!([check_row("pass", "Tường dày 200"), check_row("unchecked", "Chiều cao cửa")]);
    check_event(
        &mut store,
        json!({"type": "cad.check.ended", "sessionId": "s1", "checkId": "k9", "status": "completed", "stale": false, "rows": rows}),
    );
    let checks: Vec<ChatMessage> = shown(&store).into_iter().filter(|message| matches!(message, ChatMessage::Check(_))).collect();
    let filled =
        report("k9", CheckStatus::Completed, vec![shown_row(Verdict::Pass, "Tường dày 200"), shown_row(Verdict::Unchecked, "Chiều cao cửa")]);
    assert_eq!(checks, [ChatMessage::Check(filled)], "the same card, filled");
}

#[test]
fn every_unchecked_row_is_shown() {
    let verdicts = ["pass", "unchecked", "fail", "unchecked", "pass", "unchecked", "fail", "unchecked", "pass", "unchecked", "fail", "pass"];
    let rows: Vec<Value> = verdicts.iter().enumerate().map(|(i, verdict)| check_row(verdict, &format!("Yêu cầu {}", i + 1))).collect();
    let store = drafter_open(json!({"checks": [{"id": "k1", "afterSeq": 5, "status": "completed", "stale": false, "rows": rows}]}));
    let Some(ChatMessage::Check(shown_report)) = shown(&store).pop() else { panic!("no report") };
    assert_eq!(shown_report.rows.len(), 12);
    assert_eq!(shown_report.rows.iter().filter(|row| row.verdict == Verdict::Unchecked).count(), 5);
    let order: Vec<String> = shown_report.rows.iter().map(|row| row.requirement.clone()).collect();
    assert_eq!(order, (1..=12).map(|n| format!("Yêu cầu {n}")).collect::<Vec<_>>(), "in the order received");
}

#[test]
fn the_switch_posts_sessions_cad_check_with_auto() {
    let mut store = drafter_open(json!({"cadAutoCheck": true}));
    store.set_auto_check(false);
    let posted = sent(&mut store, "sessions.cadCheck");
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["params"], json!({"sessionId": "s1", "auto": false}));
    assert_eq!(store.current(&std::collections::HashMap::new()).unwrap().auto_check, Some(false), "shown at once");
    answer(&mut store, &posted[0], json!({"auto": false}));
    assert_eq!(store.current(&std::collections::HashMap::new()).unwrap().auto_check, Some(false));
    // "Kiểm tra lại": pi-core names the check it started.
    store.run_check();
    let posted = sent(&mut store, "sessions.cadCheck");
    assert_eq!(posted[0]["params"], json!({"sessionId": "s1", "run": true}));
    answer(&mut store, &posted[0], json!({"auto": false, "checkId": "k5"}));
    assert_eq!(shown(&store).last(), Some(&ChatMessage::Check(report("k5", CheckStatus::Running, Vec::new()))));
    // A chat whose pi-core has no independent checks sends neither.
    let mut old = drafter_open(json!({}));
    old.set_auto_check(true);
    old.run_check();
    assert!(sent(&mut old, "sessions.cadCheck").is_empty());
}

#[test]
fn a_refused_switch_goes_back() {
    let mut store = drafter_open(json!({"cadAutoCheck": true}));
    store.set_auto_check(false);
    let posted = sent(&mut store, "sessions.cadCheck").remove(0);
    answer(&mut store, &posted, json!({"error": {"code": "not_found", "message": "not found"}}));
    let open = store.current(&std::collections::HashMap::new()).unwrap();
    assert_eq!(open.auto_check, Some(true));
    assert!(open.error.is_some());
}

#[test]
fn the_fix_sends_the_fixed_sentence_once() {
    let rows = json!([check_row("fail", "Cửa D1 rộng 900"), check_row("pass", "Tường dày 200")]);
    let mut store =
        drafter_open(json!({"cadAutoCheck": true, "checks": [{"id": "k1", "afterSeq": 5, "status": "completed", "stale": false, "rows": rows}]}));
    assert!(sent(&mut store, "agent.run").is_empty(), "nothing is sent without a press");
    store.fix_failed("k-fix".into());
    let posted = sent(&mut store, "agent.run");
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["params"]["text"], cadcraft_ui_egui::assistant::check::FIX_FAILED);
    assert_eq!(posted[0]["params"]["sessionId"], "s1");
    assert_eq!(cadcraft_ui_egui::assistant::check::FIX_FAILED, "Sửa các mục KHÔNG ĐẠT trong báo cáo kiểm tra độc lập.");
    let fixed = shown(&store).into_iter().find_map(|message| if let ChatMessage::Check(report) = message { Some(report) } else { None });
    assert!(fixed.is_some_and(|report| report.fix_sent && !report.fixable()));
    store.fix_failed("k-fix-2".into());
    assert!(sent(&mut store, "agent.run").is_empty(), "once per report");
}

#[test]
fn a_report_without_a_failed_row_or_a_stale_one_is_not_fixed() {
    for (stale, verdict) in [(false, "pass"), (true, "fail")] {
        let rows = json!([check_row(verdict, "Cửa D1 rộng 900")]);
        let mut store = drafter_open(json!({"checks": [{"id": "k1", "afterSeq": 5, "status": "completed", "stale": stale, "rows": rows}]}));
        store.fix_failed("k-fix".into());
        assert!(sent(&mut store, "agent.run").is_empty(), "stale {stale}, {verdict}");
    }
}

#[test]
fn an_event_for_a_chat_that_is_not_in_view_goes_to_that_chat() {
    let mut store = listed(json!([row("s1", "2026-11-23T08:00:00Z", KEY, None)]));
    store.set_view(Some(tab_of(1, KEY, None)));
    let history = sent(&mut store, "sessions.history").remove(0);
    answer(&mut store, &history, json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": two_turns(), "cadAutoCheck": true}));
    store.set_view(Some(tab_of(2, KEY_2, None)));
    check_event(&mut store, json!({"type": "cad.check.started", "sessionId": "s1", "checkId": "k1"}));
    assert!(!shown(&store).iter().any(|message| matches!(message, ChatMessage::Check(_))), "tab 2's chat is untouched");
    store.set_view(Some(tab_of(1, KEY, None)));
    assert_eq!(shown(&store).last(), Some(&ChatMessage::Check(report("k1", CheckStatus::Running, Vec::new()))));
}

#[test]
fn a_check_that_ended_before_the_history_read_keeps_its_report() {
    let mut store = drafter_open(json!({"cadAutoCheck": true}));
    check_event(&mut store, json!({"type": "cad.check.started", "sessionId": "s1", "checkId": "k1"}));
    let rows = json!([check_row("fail", "Cửa D1 rộng 900")]);
    check_event(
        &mut store,
        json!({"type": "cad.check.ended", "sessionId": "s1", "checkId": "k1", "status": "completed", "stale": false, "rows": rows}),
    );
    // A run's end reads the history again; one read before the check ended still has it running.
    store.on_frame(super::frames::parse(
        &json!({"type": "event", "event": "run.started", "payload": {"type": "run.started", "runId": "r9", "sessionKey": "web:u1:s1"}}).to_string(),
    ));
    store.on_frame(super::frames::parse(
        &json!({"type": "event", "event": "run.end", "payload": {"type": "run.end", "runId": "r9", "status": "completed", "text": ""}}).to_string(),
    ));
    let history = sent(&mut store, "sessions.history").remove(0);
    let running = json!([{"id": "k1", "afterSeq": 5, "status": "running", "stale": false, "rows": null}]);
    answer(&mut store, &history, json!({"sessionKey": "web:u1:s1", "approvals": [], "messages": two_turns(), "checks": running}));
    let Some(ChatMessage::Check(kept)) = shown(&store).pop() else { panic!("no report") };
    assert_eq!(kept.status, CheckStatus::Completed);
}
