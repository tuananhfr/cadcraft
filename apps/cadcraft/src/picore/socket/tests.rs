//! The socket against a local tungstenite server on `127.0.0.1:0`, with short timings.
#![expect(clippy::result_large_err, reason = "tungstenite's handshake callback returns its HTTP response as the error")]

use std::cell::Cell;
use std::io::Write;
use std::net::TcpListener;
use std::rc::Rc;

use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};

use super::*;
use crate::picore::Picore;
use crate::picore::token_store::{Device, FileStore, TokenStore};

fn fast() -> Timing {
    Timing {
        reply: Duration::from_millis(100),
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

#[test]
fn sends_hello_first() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
    assert_eq!(picore.status(), PicoreStatus::Off);
    picore.connect(&server, "device-token-1", "PC-1");
    let (mut socket, authorization) = accept(&listener);
    assert_eq!(authorization.as_deref(), Some("Bearer device-token-1"));
    let hello = read_hello(&mut socket);
    assert_eq!(hello["protocol"], 3);
    assert_eq!(hello["app"], env!("CARGO_PKG_VERSION"));
    assert_eq!(hello["name"], "PC-1");
    assert!(hello["canEdit"].is_boolean());
    assert_eq!(wait_for(&picore, |s| matches!(s, PicoreStatus::Connected { .. })), PicoreStatus::Connected { email_or_name: "PC-1".into() });
    // Before the first drain the socket thread knows no tab yet.
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": false, "view": null}));
    // The first drain reports this app's `canEdit` (no licence service, so edits are allowed) and the tab in view.
    let mut app = app();
    picore.drain(&mut app, &egui::Context::default());
    let view = json!({"id": app.session.docs[app.session.active].uid.to_string(), "title": app.session.docs[app.session.active].title});
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": true, "view": view}));
    picore.disconnect();
    assert_eq!(picore.status(), PicoreStatus::Off);
}

#[test]
fn requests_run_on_the_egui_thread_and_are_answered() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { reply: Duration::from_secs(30), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { reply: Duration::from_secs(30), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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

#[test]
fn reconnects_with_backoff() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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

#[test]
fn silence_ends_the_connection() {
    let (listener, server) = listen();
    let idle = Duration::from_millis(300);
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { idle, backoff_start: Duration::from_millis(500), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { ping: Duration::from_millis(100), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { idle: Duration::from_millis(300), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { reply: Duration::from_secs(30), ..fast() });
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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
    let mut picore = Picore::new(egui::Context::default());
    picore.connect("http://example.com", "t", "");
    assert!(matches!(picore.status(), PicoreStatus::Failed(_)));
    assert!(!computer_name().is_empty());
}

#[test]
fn state_is_sent_when_the_active_tab_or_its_title_changes() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    read_hello(&mut socket);
    read_state(&mut socket);
    let mut app = app();
    let ctx = egui::Context::default();
    let viewing = |app: &cadcraft_ui_egui::CadApp| {
        let doc = &app.session.docs[app.session.active];
        json!({"id": doc.uid.to_string(), "title": doc.title})
    };
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"], viewing(&app));
    picore.drain(&mut app, &ctx);
    quiet(&mut socket, Duration::from_millis(200));
    let active = app.session.active;
    app.session.docs[active].title = "Mặt bằng.dwg".into();
    picore.drain(&mut app, &ctx);
    assert_eq!(read_state(&mut socket)["view"], json!({"id": app.session.docs[active].uid.to_string(), "title": "Mặt bằng.dwg"}));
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
    assert_eq!(read_state(&mut socket), json!({"t": "state", "canEdit": true, "view": null}));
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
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
    let mut picore = Picore::with_timing(egui::Context::default(), fast());
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 3);
    refuse_protocol(&mut socket);
    let (mut second, _) = accept(&listener);
    assert_eq!(read_hello(&mut second)["protocol"], 2);
    assert_eq!(read_state(&mut second)["view"], Value::Null, "protocol 2 still reports the tab in view");
    refuse_protocol(&mut second);
    let (mut third, _) = accept(&listener);
    assert_eq!(read_hello(&mut third)["protocol"], 1);
    drop(third);
    let (mut fourth, _) = accept(&listener);
    assert_eq!(read_hello(&mut fourth)["protocol"], 1, "it stays on protocol 1");
    picore.disconnect();
}

#[test]
fn turn_end_and_a_reconnect_end_the_agents_group() {
    let (listener, server) = listen();
    let mut picore = Picore::with_timing(egui::Context::default(), Timing { reply: Duration::from_secs(30), ..fast() });
    picore.connect(&server, "t", "PC");
    let (mut socket, _) = accept(&listener);
    assert_eq!(read_hello(&mut socket)["protocol"], 3);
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
    assert_eq!(read_hello(&mut second)["protocol"], 3);
    drain_until(&mut picore, &mut app, &|app| group(app).is_none());
    assert_eq!(group(&app), None, "the reconnect closed the group");
    assert_eq!(app.session.state().unwrap().undo.len(), 2, "one step per turn");
    picore.disconnect();
}

#[test]
fn disconnect_revoke_and_replaced_end_the_agents_group() {
    for how in ["disconnect", "revoked", "replaced"] {
        let (listener, server) = listen();
        let mut picore = Picore::with_timing(egui::Context::default(), Timing { reply: Duration::from_secs(30), ..fast() });
        picore.connect(&server, "t", "PC");
        let (mut socket, _) = accept(&listener);
        assert_eq!(read_hello(&mut socket)["protocol"], 3);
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
