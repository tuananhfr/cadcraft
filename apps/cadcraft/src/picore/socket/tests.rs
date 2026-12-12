//! The socket against a local tungstenite server on `127.0.0.1:0`, with short timings.
#![expect(clippy::result_large_err, reason = "tungstenite's handshake callback returns its HTTP response as the error")]

use std::cell::Cell;
use std::io::Write;
use std::net::TcpListener;
use std::rc::Rc;

use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};

use cadcraft_ui_egui::picore::{PicoreHost, Status};

use super::*;
use crate::picore::drawing_ref::window_id;
use crate::picore::pairing::Opener;
use crate::picore::protocol::PROTOCOL_3;
use crate::picore::token_store::{Device, FileStore, TokenStore};
use crate::picore::{DesktopPicore, Picore};

fn fast() -> Timing {
    Timing {
        reply: Duration::from_millis(100),
        backoff_start: Duration::from_millis(50),
        backoff_max: Duration::from_millis(400),
        idle: Duration::from_secs(10),
        ping: Duration::from_secs(10),
        transfer: Duration::from_secs(10),
    }
}

fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    (listener, server)
}

/// Accepts one WebSocket and returns it with the request's `Authorization`.
fn accept(listener: &TcpListener) -> (WebSocket<TcpStream>, Option<String>) {
    let (stream, _) = listener.accept().unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut authorization = None;
    let socket = tungstenite::accept_hdr(stream, |request: &Upgrade, response: Response| {
        authorization = request.headers().get("authorization").and_then(|v| v.to_str().ok()).map(str::to_owned);
        Ok(response)
    })
    .unwrap();
    (socket, authorization)
}

/// The next JSON frame other than `state`.
fn next_frame(socket: &mut WebSocket<TcpStream>) -> Value {
    loop {
        if let Message::Text(text) = socket.read().unwrap() {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["t"] != "state" {
                return frame;
            }
        }
    }
}

/// The next text frame, which must be a `state`.
fn read_state(socket: &mut WebSocket<TcpStream>) -> Value {
    loop {
        if let Message::Text(text) = socket.read().unwrap() {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            assert_eq!(frame["t"], "state", "{frame}");
            return frame;
        }
    }
}

/// No text frame arrives within `wait`.
fn quiet(socket: &mut WebSocket<TcpStream>, wait: Duration) {
    socket.get_mut().set_read_timeout(Some(wait)).unwrap();
    if let Ok(Message::Text(text)) = socket.read() {
        panic!("unexpected frame {}", text.as_str());
    }
    socket.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
}

/// The `hello` that opens a connection.
fn read_hello(socket: &mut WebSocket<TcpStream>) -> Value {
    let Message::Text(first) = socket.read().unwrap() else { panic!("the first frame is not text") };
    let hello: Value = serde_json::from_str(first.as_str()).unwrap();
    assert_eq!(hello["t"], "hello");
    hello
}

fn wait_for(picore: &Picore, want: impl Fn(&PicoreStatus) -> bool) -> PicoreStatus {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let status = picore.status();
        if want(&status) || Instant::now() > until {
            return status;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn app() -> cadcraft_ui_egui::CadApp {
    crate::install_io();
    let mut app = cadcraft_ui_egui::CadApp::new(cadcraft_engine::Session::new(), cadcraft_ui_egui::Services::default());
    app.session.new_drawing(true);
    app
}

/// The protocol 4 `view` of the active tab of a drawing with no AI work and no file.
fn view_of(app: &cadcraft_ui_egui::CadApp) -> Value {
    let doc = &app.session.docs[app.session.active];
    json!({"id": doc.uid.to_string(), "title": doc.title, "drawing": {"key": doc.doc.agent.key, "saved": false}})
}

fn is_window_id(value: &Value) -> bool {
    value.as_str().is_some_and(|w| w.len() == 32 && w.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)))
}

/// Runs one egui pass in which the window has, or has not, the OS focus.
fn focus(ctx: &egui::Context, focused: bool) {
    let mut input = egui::RawInput::default();
    if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
        viewport.focused = Some(focused);
    }
    ctx.run_ui(input, |_| {}).drop_without_applying_deltas();
}

#[test]
fn sends_hello_first() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    assert_eq!(picore.status(), PicoreStatus::Off);
    picore.connect(&server, "device-token-1", "PC-1");
    let (mut socket, authorization) = accept(&listener);
    assert_eq!(authorization.as_deref(), Some("Bearer device-token-1"));
    let hello = read_hello(&mut socket);
    assert_eq!(hello["protocol"], 6);
    assert!(is_window_id(&hello["window"]), "{hello}");
    assert_eq!(hello["app"], env!("CARGO_PKG_VERSION"));
    assert_eq!(hello["name"], "PC-1");
    assert!(hello["canEdit"].is_boolean());
    assert_eq!(hello["receipts"], 1, "this app answers receipts");
    assert_eq!(hello["files"], 1, "this app opens by link and saves by upload");
    assert_eq!(wait_for(&picore, |s| matches!(s, PicoreStatus::Connected { .. })), PicoreStatus::Connected { email_or_name: "PC-1".into() });
    // Before the first drain the socket thread knows no tab yet.
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": false, "active": false, "view": null}));
    // The first drain reports this app's `canEdit` (no licence service, so edits are allowed) and the tab in view.
    let mut app = app();
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": true, "active": false, "view": view_of(&app)}));
    picore.disconnect();
    assert_eq!(picore.status(), PicoreStatus::Off);
}

#[test]
fn requests_run_on_the_egui_thread_and_are_answered() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    let request = json!({"t": "req", "id": "r1", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(request.to_string())).unwrap();
    let mut app = app();
    let docs = app.session.docs.len();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.docs.len() == docs && Instant::now() < until {
        picore.drain(&mut app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.session.docs.len(), docs + 1);
    let reply = next_frame(&mut socket);
    assert_eq!(reply["t"], "res");
    assert_eq!(reply["id"], "r1");
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["drawing"], app.session.docs[docs].uid.to_string(), "the new tab: {reply}");
    assert!(reply["result"]["content"].is_array(), "{reply}");
    socket.send(Message::text(r#"{"t":"req","id":"r2","tool":"render"}"#)).unwrap();
    let reply = next_frame(&mut socket);
    assert_eq!((reply["id"].as_str(), reply["error"].as_str()), (Some("r2"), Some("bad_request")), "{reply}");
}

#[test]
fn requests_queued_when_the_connection_drops_never_run() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    let request = json!({"t": "req", "id": "orphan", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(request.to_string())).unwrap();
    let link = picore.link.as_ref().unwrap();
    assert!(matches!(link.from_socket.recv_timeout(Duration::from_secs(10)), Ok(ToApp::Connected)), "the hello comes first");
    let Ok(ToApp::Job(job)) = link.from_socket.recv_timeout(Duration::from_secs(10)) else { panic!("the request did not reach the app") };
    assert_eq!(job.request.id, "orphan");
    drop(socket);
    // The next connection comes only after the lost one has ended.
    let (mut second, _) = accept(&listener);
    assert_eq!(next_frame(&mut second)["t"], "hello");
    assert!(!job.begin(), "pi-core gave up on it with the connection");
    let mut app = app();
    let docs = app.session.docs.len();
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(app.session.docs.len(), docs);
    second.get_mut().set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    loop {
        match second.read() {
            Ok(Message::Text(text)) => assert!(!text.as_str().contains("orphan"), "{}", text.as_str()),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    picore.disconnect();
}

#[test]
fn reply_timeout_after_60s() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    let request = json!({"t": "req", "id": "slow", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(request.to_string())).unwrap();
    let reply = next_frame(&mut socket);
    assert_eq!(
        reply,
        json!({"t": "res", "id": "slow", "ok": false, "error": "timeout", "message": "The command took longer than 60 s; it may or may not have been applied. Inspect the drawing first."})
    );
    // The egui thread reaches the request only now: pi-core was told it timed out, so it never runs.
    let mut app = app();
    let docs = app.session.docs.len();
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(app.session.docs.len(), docs);
}

/// Asks what became of `of` and returns the answer's `outcome`.
fn receipt(socket: &mut WebSocket<TcpStream>, ask: &str, of: &str) -> Value {
    socket.send(Message::text(json!({"t": "receipt", "id": ask, "of": of}).to_string())).unwrap();
    let answer = next_frame(socket);
    assert_eq!((answer["t"].as_str(), answer["id"].as_str(), answer["of"].as_str()), (Some("receipt_res"), Some(ask), Some(of)), "{answer}");
    answer
}

#[test]
fn a_timed_out_request_is_refused_by_receipt_and_never_runs_again() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    let request = json!({"t": "req", "id": "slow", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(request.to_string())).unwrap();
    assert_eq!(next_frame(&mut socket)["error"], "timeout");
    // Answered on the socket thread, with no drain of the egui thread.
    assert_eq!(receipt(&mut socket, "q1", "slow")["outcome"], "refused");
    assert_eq!(receipt(&mut socket, "q2", "never-sent")["outcome"], "unknown");
    socket.send(Message::text(request.to_string())).unwrap();
    let again = next_frame(&mut socket);
    assert_eq!((again["id"].as_str(), again["error"].as_str()), (Some("slow"), Some("bad_request")), "{again}");
    let mut app = app();
    let docs = app.session.docs.len();
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(app.session.docs.len(), docs, "neither delivery ran");
    picore.disconnect();
}

#[test]
fn a_request_that_ran_is_applied_and_one_cut_by_a_drop_is_refused_on_the_next_connection() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    let ran = json!({"t": "req", "id": "ran", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(ran.to_string())).unwrap();
    let mut app = app();
    let docs = app.session.docs.len();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.docs.len() == docs && Instant::now() < until {
        picore.drain(&mut app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(next_frame(&mut socket)["id"], "ran");
    assert_eq!(receipt(&mut socket, "q1", "ran")["outcome"], "applied");

    let cut = json!({"t": "req", "id": "cut", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(cut.to_string())).unwrap();
    // Asked on the same connection, it is still waiting for the egui thread.
    assert_eq!(receipt(&mut socket, "q2", "cut")["outcome"], "running");
    drop(socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(next_frame(&mut second)["t"], "hello");
    assert_eq!(receipt(&mut second, "q3", "cut")["outcome"], "refused");
    assert_eq!(receipt(&mut second, "q4", "ran")["outcome"], "applied", "the ledger outlives the connection");
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(app.session.docs.len(), docs + 1, "the cut request never ran");
    picore.disconnect();
}

#[test]
fn reconnects_with_backoff() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    // Each connection is dropped before the WebSocket handshake, so none succeeds.
    let mut accepted = Vec::new();
    for _ in 0..6 {
        let (stream, _) = listener.accept().unwrap();
        accepted.push(Instant::now());
        drop(stream);
    }
    let gaps: Vec<Duration> = accepted.windows(2).map(|w| w[1] - w[0]).collect();
    let ms = |gap: &Duration| gap.as_millis();
    assert!(ms(&gaps[0]) >= 45, "{gaps:?}");
    assert!(ms(&gaps[1]) >= 95, "{gaps:?}");
    assert!(ms(&gaps[2]) >= 195, "{gaps:?}");
    assert!(ms(&gaps[3]) >= 395, "{gaps:?}");
    assert!(ms(&gaps[4]) >= 395 && ms(&gaps[4]) < 1500, "capped at the maximum: {gaps:?}");
    assert!(matches!(picore.status(), PicoreStatus::Failed(_) | PicoreStatus::Connecting), "{:?}", picore.status());
    picore.disconnect();
}

#[test]
fn bye_revokes_and_stops() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    let revoked = Rc::new(Cell::new(0));
    let seen = revoked.clone();
    picore.on_revoked(Box::new(move || seen.set(seen.get() + 1)));
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    socket.send(Message::text(r#"{"t":"bye","reason":"revoked"}"#)).unwrap();
    let _ = socket.close(Some(CloseFrame { code: CloseCode::from(CLOSE_REVOKED), reason: Utf8Bytes::from_static("revoked") }));
    let _ = socket.flush();
    assert_eq!(wait_for(&picore, |s| *s == PicoreStatus::Revoked), PicoreStatus::Revoked);
    picore.drain(&mut app(), &egui::Context::default());
    assert_eq!(revoked.get(), 1);
    // No reconnect, well past the backoff.
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(listener.accept().is_err(), "the app connected again after bye");
    assert_eq!(picore.status(), PicoreStatus::Revoked);
}

#[test]
fn replaced_keeps_the_token() {
    let (listener, server) = listen();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(FileStore::new(dir.path().join("picore-token.json")));
    let device = Device { server: server.clone(), token: "device-token-0123456789".into(), email: "an@example.com".into() };
    store.save(&device).unwrap();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    let cleared = store.clone();
    picore.on_revoked(Box::new(move || cleared.clear().unwrap()));
    picore.connect(&server, &device.token, "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    socket.send(Message::text(r#"{"t":"bye","reason":"replaced"}"#)).unwrap();
    let _ = socket.close(Some(CloseFrame { code: CloseCode::from(CLOSE_REVOKED), reason: Utf8Bytes::from_static("replaced") }));
    let _ = socket.flush();
    assert_eq!(wait_for(&picore, |s| *s == PicoreStatus::Replaced), PicoreStatus::Replaced);
    picore.drain(&mut app(), &egui::Context::default());
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(listener.accept().is_err(), "the app connected again after bye replaced");
    assert_eq!(picore.status(), PicoreStatus::Replaced);
    assert_eq!(store.load().unwrap(), Some(device), "the other window's link does not remove this computer's key");
}

/// Accepts the next device socket with its `Authorization`; the host's chat sockets arriving on
/// the same listener are kept open in `chats`, unanswered.
fn accept_device(listener: &TcpListener, chats: &mut Vec<WebSocket<TcpStream>>) -> (WebSocket<TcpStream>, Option<String>) {
    loop {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let (mut path, mut authorization) = (String::new(), None);
        let socket = tungstenite::accept_hdr(stream, |request: &Upgrade, response: Response| {
            path = request.uri().path().to_owned();
            authorization = request.headers().get("authorization").and_then(|v| v.to_str().ok()).map(str::to_owned);
            Ok(response)
        })
        .unwrap();
        if path == "/api/cad-device/ws" {
            return (socket, authorization);
        }
        chats.push(socket);
    }
}

fn revoke(socket: &mut WebSocket<TcpStream>) {
    socket.send(Message::text(r#"{"t":"bye","reason":"revoked"}"#)).unwrap();
    let _ = socket.close(Some(CloseFrame { code: CloseCode::from(CLOSE_REVOKED), reason: Utf8Bytes::from_static("revoked") }));
    let _ = socket.flush();
}

/// A host paired as `device`, its device socket accepted and greeted.
fn paired_host(
    listener: &TcpListener,
    server: &str,
    store: Arc<FileStore>,
    device: &Device,
    chats: &mut Vec<WebSocket<TcpStream>>,
) -> (DesktopPicore, WebSocket<TcpStream>) {
    store.save(device).unwrap();
    let open: Opener = Arc::new(|_: &str| Err("no browser in tests".to_owned()));
    let host = DesktopPicore::new(egui::Context::default(), store, open, server);
    host.resume();
    let (mut socket, authorization) = accept_device(listener, chats);
    assert_eq!(authorization, Some(format!("Bearer {}", device.token)));
    assert_eq!(read_hello(&mut socket)["t"], "hello");
    (host, socket)
}

#[test]
fn a_revoked_window_picks_up_the_token_another_window_paired() {
    let (listener, server) = listen();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(FileStore::new(dir.path().join("picore-token.json")));
    let mut chats = Vec::new();
    let first = Device { server: server.clone(), token: "device-token-one-0123456789".into(), email: "an@example.com".into() };
    let (host, mut socket) = paired_host(&listener, &server, store.clone(), &first, &mut chats);
    // Another window of this computer paired again: pi-core revoked only the token it replaced.
    let second = Device { token: "device-token-two-0123456789".into(), ..first.clone() };
    store.save(&second).unwrap();
    revoke(&mut socket);
    let mut app = app();
    let until = Instant::now() + Duration::from_secs(10);
    while host.status() != Status::Revoked && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    while host.status() == Status::Revoked && Instant::now() < until {
        host.drain(&mut app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_socket, authorization) = accept_device(&listener, &mut chats);
    assert_eq!(authorization, Some(format!("Bearer {}", second.token)));
    assert_eq!(store.load().unwrap(), Some(second), "the other window's token stays");
}

#[test]
fn a_revoked_window_clears_its_own_token() {
    let (listener, server) = listen();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(FileStore::new(dir.path().join("picore-token.json")));
    let mut chats = Vec::new();
    let device = Device { server: server.clone(), token: "device-token-one-0123456789".into(), email: "an@example.com".into() };
    let (host, mut socket) = paired_host(&listener, &server, store.clone(), &device, &mut chats);
    revoke(&mut socket);
    let mut app = app();
    let until = Instant::now() + Duration::from_secs(10);
    while store.load().unwrap().is_some() && Instant::now() < until {
        host.drain(&mut app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(store.load().unwrap(), None);
    assert_eq!(host.status(), Status::Revoked);
}

#[test]
fn silence_ends_the_connection() {
    let (listener, server) = listen();
    let idle = Duration::from_millis(300);
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { idle, backoff_start: Duration::from_millis(500), ..fast() });
    picore.connect(&server, "t", "PC");
    // Kept open but never read or written, as a connection dropped without a FIN.
    let (_silent, _) = accept(&listener);
    assert!(matches!(wait_for(&picore, |s| matches!(s, PicoreStatus::Connected { .. })), PicoreStatus::Connected { .. }));
    let connected = Instant::now();
    assert_eq!(wait_for(&picore, |s| matches!(s, PicoreStatus::Failed(_))), PicoreStatus::Failed("no answer from pi-core".into()));
    assert!(connected.elapsed() >= idle - Duration::from_millis(50), "{:?}", connected.elapsed());
    let (mut second, _) = accept(&listener);
    assert_eq!(next_frame(&mut second)["t"], "hello");
    picore.disconnect();
}

#[test]
fn pings_while_idle() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { ping: Duration::from_millis(100), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    let started = Instant::now();
    socket.get_mut().set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    let pinged = loop {
        match socket.read() {
            Ok(Message::Ping(_)) => break true,
            Ok(_) if started.elapsed() < Duration::from_secs(1) => {}
            _ => break false,
        }
    };
    assert!(pinged && started.elapsed() < Duration::from_secs(1), "no ping within 1 s: {:?}", started.elapsed());
    picore.disconnect();
}

#[test]
fn any_frame_keeps_it_alive() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { idle: Duration::from_millis(300), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    socket.get_mut().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    let started = Instant::now();
    let mut pinged = started - Duration::from_secs(1);
    while started.elapsed() < Duration::from_secs(1) {
        if pinged.elapsed() >= Duration::from_millis(100) {
            socket.send(Message::Ping(Vec::new().into())).unwrap();
            pinged = Instant::now();
        }
        match socket.read() {
            Ok(Message::Close(frame)) => panic!("the app closed a live connection: {frame:?}"),
            Ok(_) => {}
            Err(Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(error) => panic!("the connection ended: {error}"),
        }
    }
    assert!(matches!(picore.status(), PicoreStatus::Connected { .. }), "{:?}", picore.status());
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "the app reconnected");
    picore.disconnect();
}

#[test]
fn too_many_waiting_requests_are_busy() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    for n in 0..=MAX_PENDING {
        let request = json!({"t": "req", "id": format!("r{n}"), "session": "s", "tool": "new_drawing", "arguments": {}});
        socket.send(Message::text(request.to_string())).unwrap();
    }
    let reply = next_frame(&mut socket);
    assert_eq!(
        reply,
        json!({"t": "res", "id": format!("r{MAX_PENDING}"), "ok": false, "error": "busy", "message": "UbotCAD has too many pi-core requests waiting; try again in a moment."})
    );
    assert_ne!(protocol::TOO_MANY_MESSAGE, protocol::BUSY_MESSAGE);
    picore.disconnect();
}

#[test]
fn unauthorized_token_revokes_and_stops() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "revoked-token", "PC");
    let (stream, _) = listener.accept().unwrap();
    let refused = tungstenite::accept_hdr(stream, |_: &Upgrade, _: Response| {
        let mut response = ErrorResponse::new(Some("Invalid device token".into()));
        *response.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED;
        Err(response)
    });
    assert!(refused.is_err());
    assert_eq!(wait_for(&picore, |s| *s == PicoreStatus::Revoked), PicoreStatus::Revoked);
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert!(listener.accept().is_err(), "the app connected again with a refused token");
}

#[test]
fn message_over_limit_closes_1009() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    next_frame(&mut socket);
    // Only the header of a text frame one byte over the limit: the app must refuse it from the length alone.
    let length = u64::try_from(MAX_MESSAGE_BYTES).unwrap() + 1;
    let mut header = vec![0x81, 127];
    header.extend_from_slice(&length.to_be_bytes());
    socket.get_mut().write_all(&header).unwrap();
    let code = loop {
        match socket.read() {
            Ok(Message::Close(frame)) => break frame.map(|frame| u16::from(frame.code)),
            Ok(_) => {}
            Err(error) => panic!("no close frame: {error}"),
        }
    };
    assert_eq!(code, Some(1009));
    picore.disconnect();
}

#[test]
fn server_addresses() {
    assert_eq!(ws_url("https://pi-core.tekshot.ai/").unwrap(), "wss://pi-core.tekshot.ai/api/cad-device/ws");
    assert_eq!(ws_url(" http://127.0.0.1:8787 ").unwrap(), "ws://127.0.0.1:8787/api/cad-device/ws");
    assert_eq!(ws_url("http://localhost:3000").unwrap(), "ws://localhost:3000/api/cad-device/ws");
    assert_eq!(ws_url("http://[::1]:3000").unwrap(), "ws://[::1]:3000/api/cad-device/ws");
    for refused in ["http://example.com", "http://127.0.0.1.example.com", "ftp://x", "", "https://", "pi-core.tekshot.ai"] {
        assert!(ws_url(refused).is_err(), "{refused}");
    }
    let mut picore = Picore::new(egui::Context::default(), window_id());
    picore.connect("http://example.com", "t", "");
    assert!(matches!(picore.status(), PicoreStatus::Failed(_)));
    assert!(!computer_name().is_empty());
}

#[test]
fn state_is_sent_when_the_active_tab_or_its_title_changes() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    read_hello(&mut socket);
    read_state(&mut socket);
    let mut app = app();
    let ctx = egui::Context::default();
    let viewing = view_of;
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"], viewing(&app));
    picore.drain(&mut app, &ctx);
    quiet(&mut socket, Duration::from_millis(200));
    let active = app.session.active;
    app.session.docs[active].title = "Mặt bằng.dwg".into();
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"]["title"], "Mặt bằng.dwg");
    app.session.new_drawing(true);
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"], viewing(&app));
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"], viewing(&app));
    while !app.session.docs.is_empty() {
        app.session.execute("close", &json!({})).unwrap();
    }
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": true, "active": false, "view": null}));
    // A request that opens a tab reports it before the next frame.
    let request = json!({"t": "req", "id": "r1", "session": "s", "tool": "new_drawing", "arguments": {}});
    socket.send(Message::text(request.to_string())).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.docs.is_empty() && Instant::now() < until {
        picore.drain(&mut app, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut frames = [next_any(&mut socket), next_any(&mut socket)];
    frames.sort_by_key(|frame| frame["t"].as_str().map(str::to_owned));
    assert_eq!(frames[0]["t"], "res");
    assert_eq!(frames[1]["view"], viewing(&app));
    picore.disconnect();
}

/// The next text frame, whatever it is.
fn next_any(socket: &mut WebSocket<TcpStream>) -> Value {
    loop {
        if let Message::Text(text) = socket.read().unwrap() {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

#[test]
fn a_1008_close_right_after_a_protocol_2_hello_falls_back_to_1() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    // Where a server that refused protocol 3 left this app.
    picore.protocol.store(PROTOCOL_2, Ordering::Release);
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 2);
    // What a pi-core that predates protocol 2 does with its hello.
    let _ = socket.close(Some(CloseFrame { code: CloseCode::Policy, reason: Utf8Bytes::from_static("unsupported protocol") }));
    let _ = socket.flush();
    let (mut second, _) = accept(&listener);
    assert_eq!(read_hello(&mut second)["protocol"], 1);
    // Protocol 1 as before: no view in `state`, no tab in `res`.
    let mut app = app();
    picore.drain(&mut app, &egui::Context::default());
    assert_eq!(read_state(&mut second), json!({"t": "state", "canEdit": true}));
    app.session.new_drawing(true);
    picore.drain(&mut app, &egui::Context::default());
    quiet(&mut second, Duration::from_millis(200));
    let request = json!({"t": "req", "id": "r1", "session": "s", "tool": "new_drawing", "arguments": {}, "drawing": "1"});
    second.send(Message::text(request.to_string())).unwrap();
    let docs = app.session.docs.len();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.docs.len() == docs && Instant::now() < until {
        picore.drain(&mut app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    let reply = next_frame(&mut second);
    assert_eq!((reply["id"].as_str(), reply["ok"].as_bool()), (Some("r1"), Some(true)), "{reply}");
    assert!(reply.get("drawing").is_none(), "{reply}");
    // It stays on protocol 1 for this app's life, also after the connection drops.
    drop(second);
    let (mut third, _) = accept(&listener);
    assert_eq!(read_hello(&mut third)["protocol"], 1);
    picore.disconnect();
}

/// Closes `socket` as a pi-core that does not know the hello's protocol.
fn refuse_protocol(socket: &mut WebSocket<TcpStream>) {
    let _ = socket.close(Some(CloseFrame { code: CloseCode::Policy, reason: Utf8Bytes::from_static("unsupported protocol") }));
    let _ = socket.flush();
}

#[test]
fn hello_3_falls_back_to_2_then_1() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.protocol.store(PROTOCOL_3, Ordering::Release);
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    let protocol_and_files = |hello: Value| (hello["protocol"].clone(), hello["receipts"].clone(), hello["files"].clone());
    assert_eq!(protocol_and_files(read_hello(&mut socket)), (json!(3), json!(1), json!(1)));
    refuse_protocol(&mut socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(protocol_and_files(read_hello(&mut second)), (json!(2), json!(1), json!(1)), "the fallback keeps receipts and files");
    assert_eq!(read_state(&mut second)["view"], Value::Null, "protocol 2 still reports the tab in view");
    refuse_protocol(&mut second);
    let (mut third, _) = accept(&listener);
    assert_eq!(protocol_and_files(read_hello(&mut third)), (json!(1), json!(1), json!(1)), "the fallback keeps receipts and files");
    drop(third);
    let (mut fourth, _) = accept(&listener);
    assert_eq!(read_hello(&mut fourth)["protocol"], 1, "it stays on protocol 1");
    picore.disconnect();
}

#[test]
fn a_1008_close_of_a_protocol_5_hello_retries_with_4() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    // Where a server that refused protocol 6 left this app.
    picore.protocol.store(PROTOCOL_5, Ordering::Release);
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 5);
    // What a pi-core that predates protocol 5 does with its hello.
    refuse_protocol(&mut socket);
    let (mut second, _) = accept(&listener);
    let hello = read_hello(&mut second);
    assert_eq!(hello["protocol"], 4);
    assert!(is_window_id(&hello["window"]), "protocol 4 keeps the window: {hello}");
    read_state(&mut second);
    let mut app = app();
    let ctx = egui::Context::default();
    picore.drain(&mut app, &ctx);
    read_state(&mut second);
    // A protocol 4 reply says nothing of `edited`.
    let circle = json!({"t": "req", "id": "r1", "session": "s", "tool": "execute", "arguments": {"command": "circle", "params": {"center": [0, 0], "radius": 5}}});
    second.send(Message::text(circle.to_string())).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.state().unwrap().doc.entity_count() == 0 && Instant::now() < until {
        picore.drain(&mut app, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let reply = next_frame(&mut second);
    assert_eq!((reply["id"].as_str(), reply["ok"].as_bool()), (Some("r1"), Some(true)), "{reply}");
    assert!(reply.get("edited").is_none(), "{reply}");
    drop(second);
    let (mut third, _) = accept(&listener);
    assert_eq!(read_hello(&mut third)["protocol"], 4, "it stays on protocol 4");
    picore.disconnect();
}

#[test]
fn protocol_6_replies_carry_the_revision_and_a_refused_hello_retries_with_5() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 6);
    read_state(&mut socket);
    let mut app = app();
    let ctx = egui::Context::default();
    picore.drain(&mut app, &ctx);
    read_state(&mut socket);
    let circle = json!({"t": "req", "id": "r1", "session": "s", "tool": "execute", "arguments": {"command": "circle", "params": {"center": [0, 0], "radius": 5}}});
    socket.send(Message::text(circle.to_string())).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while app.session.state().unwrap().doc.entity_count() == 0 && Instant::now() < until {
        picore.drain(&mut app, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let reply = next_frame(&mut socket);
    assert_eq!((reply["id"].as_str(), reply["edited"].as_bool()), (Some("r1"), Some(true)), "{reply}");
    assert!(reply["revision"].as_u64().is_some(), "{reply}");
    // What a pi-core that predates protocol 6 does with its hello.
    refuse_protocol(&mut socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(read_hello(&mut second)["protocol"], 5);
    picore.disconnect();
}

#[test]
fn turn_end_and_a_reconnect_end_the_agents_group() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 6);
    let mut app = app();
    let ctx = egui::Context::default();
    let group = |app: &cadcraft_ui_egui::CadApp| app.session.state().unwrap().ai_group.clone();
    let circle = |id: &str, x: i32| json!({"t": "req", "id": id, "session": "s", "tool": "execute", "arguments": {"command": "circle", "params": {"center": [x, 0], "radius": 5}}});
    let drain_until = |picore: &mut Picore, app: &mut cadcraft_ui_egui::CadApp, done: &dyn Fn(&cadcraft_ui_egui::CadApp) -> bool| {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(app) && Instant::now() < until {
            picore.drain(app, &ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    socket.send(Message::text(circle("r1", 0).to_string())).unwrap();
    drain_until(&mut picore, &mut app, &|app| group(app).is_some());
    assert_eq!(group(&app).as_deref(), Some("s"));
    socket.send(Message::text(r#"{"t":"turn_end","session":"s"}"#)).unwrap();
    drain_until(&mut picore, &mut app, &|app| group(app).is_none());
    assert_eq!(group(&app), None, "turn_end closed the group");
    socket.send(Message::text(circle("r2", 20).to_string())).unwrap();
    drain_until(&mut picore, &mut app, &|app| group(app).is_some());
    assert_eq!(group(&app).as_deref(), Some("s"));
    // The connection drops before this turn's `turn_end` arrives.
    drop(socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(read_hello(&mut second)["protocol"], 6);
    drain_until(&mut picore, &mut app, &|app| group(app).is_none());
    assert_eq!(group(&app), None, "the reconnect closed the group");
    assert_eq!(app.session.state().unwrap().undo.len(), 2, "one step per turn");
    picore.disconnect();
}

#[test]
fn disconnect_revoke_and_replaced_end_the_agents_group() {
    for how in ["disconnect", "revoked", "replaced"] {
        let (listener, server) = listen();
        let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
        picore.connect(&server, "t", "PC");
        let (mut socket, _) = accept(&listener);
        assert_eq!(read_hello(&mut socket)["protocol"], 6);
        let mut app = app();
        let ctx = egui::Context::default();
        let group = |app: &cadcraft_ui_egui::CadApp| app.session.state().unwrap().ai_group.clone();
        let drain_until = |picore: &mut Picore, app: &mut cadcraft_ui_egui::CadApp, done: &dyn Fn(&cadcraft_ui_egui::CadApp) -> bool| {
            let until = Instant::now() + Duration::from_secs(5);
            while !done(app) && Instant::now() < until {
                picore.drain(app, &ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let circle = json!({"t": "req", "id": "r1", "session": "s", "tool": "execute", "arguments": {"command": "circle", "params": {"center": [0, 0], "radius": 5}}});
        socket.send(Message::text(circle.to_string())).unwrap();
        drain_until(&mut picore, &mut app, &|app| group(app).is_some());
        assert_eq!(group(&app).as_deref(), Some("s"), "{how}");
        if how == "disconnect" {
            picore.disconnect();
        } else {
            socket.send(Message::text(json!({"t": "bye", "reason": how}).to_string())).unwrap();
            let _ = socket.close(Some(CloseFrame { code: CloseCode::from(CLOSE_REVOKED), reason: Utf8Bytes::from_static(how) }));
            let _ = socket.flush();
        }
        drain_until(&mut picore, &mut app, &|app| group(app).is_none());
        assert_eq!(group(&app), None, "{how}: no turn_end comes any more");
        assert_eq!(app.session.state().unwrap().undo.len(), 1, "{how}");
        picore.disconnect();
    }
}

#[test]
fn hello_carries_one_window_id_across_reconnects() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    let first = read_hello(&mut socket);
    assert_eq!(first["protocol"], 6);
    assert!(is_window_id(&first["window"]), "{first}");
    drop(socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(read_hello(&mut second)["window"], first["window"], "a reconnect is the same window");
    // "Use this window" connects again: still the same window.
    picore.connect(&server, "t", "PC");
    let (mut third, _) = accept(&listener);
    assert_eq!(read_hello(&mut third)["window"], first["window"]);
    picore.disconnect();
}

#[test]
fn a_server_refusing_protocol_4_gets_protocol_3_frames() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
    // Where a server that refused protocol 5 left this app.
    picore.protocol.store(protocol::PROTOCOL_4, Ordering::Release);
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 4);
    refuse_protocol(&mut socket);
    let (mut second, _) = accept(&listener);
    let hello = read_hello(&mut second);
    assert_eq!(hello["protocol"], 3);
    assert!(hello.get("window").is_none(), "{hello}");
    assert_eq!(read_state(&mut second), json!({"t": "state", "canEdit": false, "view": null}));
    let mut app = app();
    let ctx = egui::Context::default();
    focus(&ctx, true);
    picore.drain(&mut app, &ctx);
    let doc = &app.session.docs[app.session.active];
    assert_eq!(read_state(&mut second), json!({"t": "state", "canEdit": true, "view": {"id": doc.uid.to_string(), "title": doc.title}}));
    // Neither the focus nor the drawing is protocol 3's business.
    focus(&ctx, false);
    picore.drain(&mut app, &ctx);
    quiet(&mut second, Duration::from_millis(200));
    picore.disconnect();
}

#[test]
fn discards_are_sent_only_on_protocol_4() {
    let discard = || cadcraft_ui_egui::AiDiscard { session: "s1".into(), drawing: "7".into(), objects: 25, partial: false };
    let ctx = egui::Context::default();
    for protocol in [PROTOCOL_3, protocol::PROTOCOL_4] {
        let (listener, server) = listen();
        let mut picore = Picore::with_timing(egui::Context::default(), window_id(), fast());
        picore.protocol.store(protocol, Ordering::Release);
        picore.connect(&server, "t", "PC");
        let (mut socket, _) = accept(&listener);
        assert_eq!(read_hello(&mut socket)["protocol"], protocol);
        read_state(&mut socket);
        let mut app = app();
        picore.drain(&mut app, &ctx);
        read_state(&mut socket);
        app.ai_discards.push(discard());
        picore.drain(&mut app, &ctx);
        assert!(app.ai_discards.is_empty(), "protocol {protocol}: the outbox empties");
        if protocol == PROTOCOL_3 {
            quiet(&mut socket, Duration::from_millis(200));
        } else {
            assert_eq!(next_frame(&mut socket), json!({"t": "discarded", "session": "s1", "drawing": "7", "objects": 25, "partial": false}));
        }
        picore.disconnect();
    }
}

#[test]
fn state_follows_focus_and_ai_work() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    read_hello(&mut socket);
    read_state(&mut socket);
    let mut app = app();
    let ctx = egui::Context::default();
    picore.drain(&mut app, &ctx);
    let first = read_state(&mut socket);
    assert_eq!((first["active"].as_bool(), &first["view"]), (Some(false), &view_of(&app)), "no AI work yet: {first}");
    focus(&ctx, true);
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["active"], true);
    picore.drain(&mut app, &ctx);
    quiet(&mut socket, Duration::from_millis(200));
    let objects = |app: &cadcraft_ui_egui::CadApp| cadcraft_engine::agent_summary(app.session.state().unwrap().drawing()).objects;
    for (n, text) in [(1, "A"), (2, "B")] {
        let params =
            json!({"region": {"name": "T1", "origin": [0, 0], "size": [8000, 6000]}, "ops": [{"op": "text", "at": [n * 1000, 0], "text": text}]});
        let request =
            json!({"t": "req", "id": format!("r{n}"), "session": "s", "tool": "execute", "arguments": {"command": "arch.apply", "params": params}});
        socket.send(Message::text(request.to_string())).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while objects(&app) < n && Instant::now() < until {
            picore.drain(&mut app, &ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut frames = [next_any(&mut socket), next_any(&mut socket)];
        frames.sort_by_key(|frame| frame["t"].as_str().map(str::to_owned));
        assert_eq!(frames[0]["ok"], true, "{}", frames[0]);
        assert_eq!(frames[1]["active"], true);
        assert_eq!(frames[1]["view"]["ai"], json!({"objects": n, "regions": ["T1"]}), "{}", frames[1]);
        picore.drain(&mut app, &ctx);
        quiet(&mut socket, Duration::from_millis(200));
    }
    focus(&ctx, false);
    picore.drain(&mut app, &ctx);
    let state = read_state(&mut socket);
    assert_eq!((state["active"].as_bool(), state["view"]["ai"]["objects"].as_u64()), (Some(false), Some(2)), "{state}");
    picore.disconnect();
}

#[test]
fn live_draft_over_the_wire() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), window_id(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    let hello = read_hello(&mut socket);
    assert_eq!((hello["protocol"].as_u64(), hello["draft"].as_u64()), (Some(6), Some(1)));
    let mut app = app();
    let ctx = egui::Context::default();
    let drain_until = |picore: &mut Picore, app: &mut cadcraft_ui_egui::CadApp, done: &dyn Fn(&cadcraft_ui_egui::CadApp) -> bool| {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(app) && Instant::now() < until {
            picore.drain(app, &ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let circle = |id: &str| {
        json!({"t": "req", "id": id, "session": "c", "turn": "chat", "tool": "execute", "draft": {"turn": "run-1", "idem": "call_1"},
               "arguments": {"command": "circle", "params": {"center": [0, 0], "radius": 5}}})
    };
    socket.send(Message::text(circle("r1").to_string())).unwrap();
    drain_until(&mut picore, &mut app, &|app| !app.ai_turns.is_empty());
    let first = next_frame(&mut socket);
    assert_eq!((first["id"].as_str(), first["ok"].as_bool()), (Some("r1"), Some(true)), "{first}");
    assert!(first.get("replayed").is_none());
    // The same tool call again: answered from the ledger.
    socket.send(Message::text(circle("r2").to_string())).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let mut again = Value::Null;
    while again.is_null() && Instant::now() < until {
        picore.drain(&mut app, &ctx);
        socket.get_mut().set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        if let Ok(Message::Text(text)) = socket.read() {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["t"] == "res" {
                again = frame;
            }
        }
    }
    socket.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    assert_eq!((again["id"].as_str(), again["replayed"].as_bool(), again["revision"].clone()), (Some("r2"), Some(true), first["revision"].clone()));
    assert_eq!(app.session.state().unwrap().doc.entity_count(), 1);
    socket.send(Message::text(r#"{"t":"turn_end","session":"chat","status":"completed","draft":1}"#)).unwrap();
    drain_until(&mut picore, &mut app, &|app| app.ai_turns.first().is_some_and(|turn| turn.status != cadcraft_ui_egui::AiTurnStatus::Open));
    let draft = next_frame(&mut socket);
    assert_eq!((draft["t"].as_str(), draft["turn"].as_str()), (Some("draft"), Some("run-1")), "{draft}");
    assert_eq!(draft["counts"]["added"], 1);
    let hash = draft["preview_hash"].as_str().unwrap().to_owned();
    socket
        .send(Message::text(
            json!({"t": "draft_decide", "id": "d1", "turn": "run-1", "model": draft["model"], "decision": "reject", "preview_hash": hash})
                .to_string(),
        ))
        .unwrap();
    drain_until(&mut picore, &mut app, &|app| app.ai_turns.is_empty());
    let decided = next_frame(&mut socket);
    assert_eq!(
        (decided["t"].as_str(), decided["decision"].as_str(), decided["by"].as_str(), decided["preview_hash"].as_str()),
        (Some("draft_decided"), Some("reject"), Some("chat"), Some(hash.as_str()))
    );
    assert_eq!(decided["id"], "d1", "the answer names the draft_decide it answers");
    assert_eq!(app.session.state().unwrap().doc.entity_count(), 0, "the chat rejected the AI's circle");
    picore.disconnect();
}
