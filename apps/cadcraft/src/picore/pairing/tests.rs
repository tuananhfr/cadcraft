//! Pairing against a stand-in for pi-core's token route and a browser that follows its redirect.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::picore::token_store::{FileStore, TokenStore};

const TOKEN: &str = "Q2hhbmdlZC1ieS10aGUtc2VydmVyLW9ubHktb25jZQA";
const CODE: &str = "Y29kZS1mcm9tLXRoZS1jYWQtbGluay1hcHByb3ZhbAA";
static NOT_CANCELLED: AtomicBool = AtomicBool::new(false);

/// pi-core's token route on `127.0.0.1:0`: hands each request's path and JSON body to the test.
fn fake_pi_core() -> (String, Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // Read the whole request: closing with unread body bytes resets the connection on Windows.
            let mut buf = Vec::new();
            let mut chunk = [0; 4096];
            let mut body = String::new();
            while let Ok(n @ 1..) = stream.read(&mut chunk) {
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let length =
                        head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)));
                    if rest.len() >= length.unwrap_or(0) {
                        body = rest.to_owned();
                        break;
                    }
                }
            }
            let path = String::from_utf8_lossy(&buf).split_whitespace().nth(1).unwrap_or_default().to_owned();
            let _ = tx.send((path, serde_json::from_str(&body).unwrap_or(Value::Null)));
            let reply = json!({"token": TOKEN, "deviceId": "6f1c2a7e-0d4b-4c2e-9a51-3b8f0e7d9c10", "email": "an@example.com"}).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (server, rx)
}

fn query(url: &str, name: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    query.split('&').find_map(|part| part.strip_prefix(&format!("{name}="))).map(decode)
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// What the browser was asked to open and the page the app answered with.
struct Visit {
    url: String,
    page: String,
}

/// The browser: the user confirms on pi-core's /cad-link page, which sends the browser to the
/// loopback callback with the code and `state` (the one asked for unless `state` replaces it).
fn browser(state: Option<String>) -> (Opener, Receiver<Visit>) {
    let (tx, rx) = channel();
    let open: Opener = Arc::new(move |url: &str| {
        let url = url.to_owned();
        let port = query(&url, "port").ok_or("no port")?;
        let state = state.clone().or_else(|| query(&url, "state")).ok_or("no state")?;
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut socket = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            write!(socket, "GET /callback?code={CODE}&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut page = String::new();
            let _ = socket.read_to_string(&mut page);
            let _ = tx.send(Visit { url, page });
        });
        Ok(())
    });
    (open, rx)
}

fn store() -> (tempfile::TempDir, FileStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = FileStore::new(dir.path().join("picore-token.json"));
    (dir, store)
}

#[test]
fn pairing_exchanges_code_with_verifier() {
    let (server, requests) = fake_pi_core();
    let (open, visits) = browser(None);
    let (_dir, store) = store();
    let device = pair(&format!("{server}/"), "Máy vẽ 1", &open, &store, &NOT_CANCELLED, Duration::from_secs(10)).unwrap();
    assert_eq!((device.server.as_str(), device.token.as_str(), device.email.as_str()), (server.as_str(), TOKEN, "an@example.com"));
    assert_eq!(store.load().unwrap(), Some(device), "the token is kept");

    let (path, body) = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(path, "/api/cad-device/token");
    assert_eq!(body["code"], CODE);
    let verifier = body["verifier"].as_str().unwrap();
    assert!(verifier.len() == 64 && verifier.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{verifier}");

    let visit = visits.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(visit.url.starts_with(&format!("{server}/cad-link?")), "{}", visit.url);
    assert_eq!(query(&visit.url, "challenge"), Some(URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))));
    assert_eq!(query(&visit.url, "name").as_deref(), Some("Máy vẽ 1"));
    let state = query(&visit.url, "state").unwrap();
    assert!(state.len() == 64 && state.bytes().all(|b| b.is_ascii_hexdigit()), "{state}");
    assert!(visit.page.starts_with("HTTP/1.1 200") && visit.page.contains("Đã kết nối UbotCAD với pi-core"), "{}", visit.page);
}

#[test]
fn pairing_sends_the_token_it_replaces() {
    const OLD: &str = "b2xkLXRva2VuLW9mLXRoaXMtY29tcHV0ZXI";
    let (server, requests) = fake_pi_core();
    let (open, _visits) = browser(None);
    let (_dir, store) = store();
    store.save(&Device { server: server.clone(), token: OLD.into(), email: "an@example.com".into() }).unwrap();
    pair(&server, "PC-1", &open, &store, &NOT_CANCELLED, Duration::from_secs(10)).unwrap();
    let (_, body) = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(body["replaces"], OLD, "{body}");

    store.clear().unwrap();
    pair(&server, "PC-1", &open, &store, &NOT_CANCELLED, Duration::from_secs(10)).unwrap();
    let (_, body) = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(body.get("replaces"), Some(&Value::Null), "an empty store replaces nothing: {body}");

    // A token goes only to the server that issued it.
    store.save(&Device { server: "https://other.example".into(), token: OLD.into(), email: String::new() }).unwrap();
    pair(&server, "PC-1", &open, &store, &NOT_CANCELLED, Duration::from_secs(10)).unwrap();
    let (_, body) = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(body.get("replaces"), Some(&Value::Null), "{body}");
}

#[test]
fn pairing_rejects_wrong_state() {
    let (server, requests) = fake_pi_core();
    let (open, visits) = browser(Some("0".repeat(64)));
    let (_dir, store) = store();
    let result = pair(&server, "PC-1", &open, &store, &NOT_CANCELLED, Duration::from_secs(2));
    assert_eq!(result, Err(Problem::TimedOut));
    assert!(visits.recv_timeout(Duration::from_secs(10)).unwrap().page.starts_with("HTTP/1.1 400"));
    assert!(requests.try_recv().is_err(), "a callback with another state never reaches pi-core");
    assert_eq!(store.load().unwrap(), None);
}

#[test]
fn pairing_refuses_plain_http_to_remote_host() {
    let opened = Arc::new(AtomicBool::new(false));
    let seen = opened.clone();
    let open: Opener = Arc::new(move |_: &str| {
        seen.store(true, Ordering::SeqCst);
        Ok(())
    });
    let (_dir, store) = store();
    for server in ["http://example.com", "http://127.0.0.1.example.com", "ftp://127.0.0.1", ""] {
        assert_eq!(pair(server, "PC-1", &open, &store, &NOT_CANCELLED, Duration::from_secs(2)), Err(Problem::Address), "{server}");
    }
    assert!(!opened.load(Ordering::SeqCst), "no browser and no request");
    assert_eq!(store.load().unwrap(), None);
}

#[test]
fn loopback_callback_requires_the_state_and_exactly_one_code() {
    let state = "a".repeat(64);
    assert_eq!(callback_code(&format!("GET /callback?code={CODE}&state={state} HTTP/1.1\r\n"), &state).as_deref(), Some(CODE));
    for line in [
        format!("GET /callback?code={CODE}&state={} HTTP/1.1", "b".repeat(64)),
        format!("GET /callback?code={CODE}&code={CODE}&state={state} HTTP/1.1"),
        format!("GET /other?code={CODE}&state={state} HTTP/1.1"),
        format!("GET /callback?code=../../x&state={state} HTTP/1.1"),
        format!("GET /callback?state={state} HTTP/1.1"),
    ] {
        assert!(callback_code(&line, &state).is_none(), "{line}");
    }
}

#[test]
fn device_names_fit_pi_core_and_are_encoded() {
    assert_eq!(device_name("  "), crate::picore::socket::computer_name());
    assert_eq!(device_name(&"𝔸".repeat(40)).encode_utf16().count(), 64, "pi-core counts UTF-16 units");
    assert_eq!(encode("Máy vẽ & 1"), "M%C3%A1y%20v%E1%BA%BD%20%26%201");
}
