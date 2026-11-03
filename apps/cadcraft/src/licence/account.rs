//! Sign-in through ubotbuild.com, as UbotBIM does: the browser opens ubotbuild.com, where the user is
//! usually signed in already (PI ID) and only confirms; ubotbuild.com hands a one-time code back to a
//! loopback port of this app (random state, S256 PKCE), which trades it for a device credential and a
//! signed 24-hour lease. The credential lives in Windows Credential Manager; the lease is renewed
//! every minute while online.
//!
//! Messages are English i18n keys (`ui-egui/src/i18n/vi.tsv`), translated where they are shown.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::lease::{self, Lease};

pub const API: &str = "https://ubotbuild.com/backend/api/v1/ubotcad";
const INTERVAL: Duration = Duration::from_secs(60);
const SIGN_IN_WAIT: Duration = Duration::from_secs(600);

pub const CHECKING: &str = "Checking your UbotCAD access…";
pub const SIGN_IN: &str = "Sign in with your UbotBuild account (PI ID) to edit drawings. You can still open and save files.";
pub const WAITING: &str = "Confirm the sign-in on ubotbuild.com in your browser.";
pub const SIGNED_IN: &str = "Signed in. UbotCAD works offline for up to 24 hours after the last check.";
pub const SIGNED_OUT: &str = "Signed out. View only; you can still save your work.";
pub const CANCELLED: &str = "Sign-in cancelled. View only; you can still save your work.";
pub const EXPIRED: &str = "Your offline access has expired or the system clock is wrong. Connect to the internet to check again.";
pub const REVOKED: &str = "Your UbotCAD access was revoked, your account is blocked or your sign-in expired. Sign in again.";
pub const OFFLINE: &str = "Can't reach ubotbuild.com. Your current access works offline until it expires.";
pub const BAD_SIGNATURE: &str = "The access signature could not be verified; editing stays off.";
pub const DENIED: &str = "The sign-in was refused or ubotbuild.com could not be reached. Try again.";
pub const TIMED_OUT: &str = "The sign-in was cancelled or timed out. Press Sign in to try again.";
pub const NO_BROWSER: &str = "Could not open the browser for sign-in.";
pub const NO_PORT: &str = "Could not open the sign-in port on this computer.";
pub const BUSY: &str = "The sign-in service is busy. Try again.";
pub const STORE_FAILED: &str = "Could not use Windows Credential Manager; editing stays off.";
pub const BAD_DEVICE: &str = "This device's sign-in data is damaged. Sign out and open UbotCAD again.";
pub const NOT_STARTED: &str = "The sign-in service did not start. Open UbotCAD again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub allowed: bool,
    pub name: Option<String>,
    /// When the signed lease ends (Unix seconds), while it permits editing.
    pub until: Option<i64>,
    pub message: &'static str,
    pub busy: bool,
    pub signed_in: bool,
    pub ready: bool,
}

struct Shared {
    lease: Option<Lease>,
    floor: i64,
    since: Instant,
    message: &'static str,
    busy: bool,
    signed_in: bool,
    ready: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Credentials {
    device: String,
    token: Option<String>,
    lease: Option<String>,
    highwater: i64,
}

enum Action {
    Login,
    Refresh,
    Logout,
}

/// Opens a URL in the system browser.
pub type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

pub struct Account {
    shared: Mutex<Shared>,
    requests: SyncSender<Action>,
    cancel: AtomicBool,
    epoch: AtomicU64,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
}

impl Account {
    /// `key` checks the leases ([`lease::public_key`] in releases).
    pub fn start(store: Box<dyn Store>, api: String, key: [u8; 32], open: Opener, wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        let (tx, rx) = sync_channel(4);
        let account = Arc::new(Self {
            shared: Mutex::new(Shared {
                lease: None,
                floor: now(),
                since: Instant::now(),
                message: CHECKING,
                busy: false,
                signed_in: false,
                ready: false,
            }),
            requests: tx,
            cancel: AtomicBool::new(false),
            epoch: AtomicU64::new(0),
        });
        let worker = account.clone();
        let spawned = std::thread::Builder::new()
            .name("ubotcad-account".into())
            .spawn(move || worker.run(rx, store.as_ref(), key, &Endpoints { api, open }, &wake));
        if spawned.is_err() {
            account.lock().message = NOT_STARTED;
        }
        account
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn view(&self) -> View {
        let state = self.lock();
        let allowed = state.lease.as_ref().is_some_and(|l| l.permits(now(), state.floor, state.since.elapsed().as_secs()));
        let message = if !allowed && state.lease.is_some() { EXPIRED } else { state.message };
        View {
            allowed,
            name: state.lease.as_ref().map(|l| l.name.clone()),
            until: state.lease.as_ref().filter(|_| allowed).map(|l| l.exp),
            message,
            busy: state.busy,
            signed_in: state.signed_in,
            ready: state.ready,
        }
    }

    fn ask(&self, action: Action) {
        {
            let mut state = self.lock();
            if state.busy {
                return;
            }
            state.busy = true;
        }
        if self.requests.try_send(action).is_err() {
            let mut state = self.lock();
            state.busy = false;
            state.message = BUSY;
        }
    }

    pub fn sign_in(&self) {
        self.cancel.store(false, Ordering::SeqCst);
        self.ask(Action::Login);
    }

    pub fn refresh(&self) {
        self.ask(Action::Refresh);
    }

    /// Stops waiting for the browser; a previous sign-in stays as it was.
    pub fn cancel_sign_in(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn sign_out(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.epoch.fetch_add(1, Ordering::SeqCst);
        {
            let mut s = self.lock();
            s.message = if s.signed_in { SIGNED_OUT } else { CANCELLED };
            s.lease = None;
            s.signed_in = false;
        }
        let _ = self.requests.try_send(Action::Logout);
    }

    fn publish(&self, credentials: &Credentials, key: &[u8; 32], message: &'static str) {
        let mut state = self.lock();
        state.lease = credentials.lease.as_deref().and_then(|raw| lease::verify(raw, &credentials.device, key).ok());
        state.floor = credentials.highwater.max(now());
        state.since = Instant::now();
        state.signed_in = credentials.token.is_some();
        state.message = message;
        state.busy = false;
    }

    fn fail(&self, message: &'static str) {
        let mut s = self.lock();
        s.busy = false;
        s.message = message;
    }

    fn run(&self, requests: Receiver<Action>, store: &dyn Store, key: [u8; 32], endpoints: &Endpoints, wake: &dyn Fn()) {
        let setup = (|| {
            let credentials = store.load()?.unwrap_or(Credentials { device: random_hex(16)?, token: None, lease: None, highwater: now() });
            if credentials.device.len() != 32 || !credentials.device.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(BAD_DEVICE);
            }
            store.save(&credentials)?;
            Ok::<_, &'static str>(credentials)
        })();
        let mut credentials = match setup {
            Ok(value) => value,
            Err(message) => {
                let mut s = self.lock();
                s.message = message;
                s.ready = true;
                drop(s);
                wake();
                return;
            }
        };
        self.publish(&credentials, &key, SIGN_IN);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(endpoints.api.starts_with("https://"))
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        self.renew(&agent, endpoints, store, &mut credentials, &key);
        self.lock().ready = true;
        wake();
        loop {
            let action = match requests.recv_timeout(INTERVAL) {
                Ok(a) => a,
                Err(RecvTimeoutError::Timeout) => Action::Refresh,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let epoch = self.epoch.load(Ordering::SeqCst);
            match action {
                Action::Login => {
                    self.lock().message = WAITING;
                    wake();
                    let result = self.browser_sign_in(&agent, endpoints, &credentials.device);
                    if self.epoch.load(Ordering::SeqCst) == epoch {
                        match result {
                            Ok((token, raw)) => match lease::verify(&raw, &credentials.device, &key) {
                                Ok(lease) => {
                                    credentials.token = Some(token);
                                    credentials.lease = Some(raw);
                                    credentials.highwater = now().max(lease.iat);
                                    if store.save(&credentials).is_ok() {
                                        self.publish(&credentials, &key, SIGNED_IN);
                                    } else {
                                        self.lock().lease = None;
                                        self.fail(STORE_FAILED);
                                    }
                                }
                                Err(_) => self.fail(BAD_SIGNATURE),
                            },
                            Err(message) => self.fail(message),
                        }
                    }
                }
                Action::Refresh => self.renew(&agent, endpoints, store, &mut credentials, &key),
                Action::Logout => {
                    let had_token = credentials.token.is_some();
                    if let Some(token) = credentials.token.as_deref() {
                        let _ = request(&agent, endpoints, "license/logout", &json!({"device": credentials.device}), Some(token));
                    }
                    credentials.token = None;
                    credentials.lease = None;
                    credentials.highwater = now();
                    let message = match store.save(&credentials) {
                        Err(_) => STORE_FAILED,
                        Ok(()) if had_token => SIGNED_OUT,
                        Ok(()) => CANCELLED,
                    };
                    self.publish(&credentials, &key, message);
                }
            }
            wake();
        }
    }

    fn renew(&self, agent: &ureq::Agent, endpoints: &Endpoints, store: &dyn Store, credentials: &mut Credentials, key: &[u8; 32]) {
        let Some(token) = credentials.token.as_deref() else {
            self.lock().busy = false;
            return;
        };
        let epoch = self.epoch.load(Ordering::SeqCst);
        let result = request(agent, endpoints, "license/refresh", &json!({"device": credentials.device}), Some(token));
        if self.epoch.load(Ordering::SeqCst) != epoch {
            return;
        }
        let renewed = result
            .as_ref()
            .ok()
            .and_then(|v| v.get("lease"))
            .and_then(Value::as_str)
            .is_some_and(|raw| lease::verify(raw, &credentials.device, key).is_ok());
        let message = apply_refresh(credentials, key, result, now());
        if !renewed {
            let s = self.lock();
            credentials.highwater =
                credentials.highwater.max(s.floor.saturating_add(i64::try_from(s.since.elapsed().as_secs()).unwrap_or(i64::MAX))).max(now());
        }
        if store.save(credentials).is_ok() {
            self.publish(credentials, key, message);
        } else {
            self.lock().lease = None;
            self.fail(STORE_FAILED);
        }
    }

    fn browser_sign_in(&self, agent: &ureq::Agent, endpoints: &Endpoints, device: &str) -> Result<(String, String), &'static str> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| NO_PORT)?;
        listener.set_nonblocking(true).map_err(|_| NO_PORT)?;
        let port = listener.local_addr().map_err(|_| NO_PORT)?.port();
        let state = random_hex(32)?;
        let verifier = random_hex(32)?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let url = format!("{}/auth/start?port={port}&device={device}&state={state}&challenge={challenge}", endpoints.api);
        (endpoints.open)(&url).map_err(|_| NO_BROWSER)?;
        let deadline = Instant::now() + SIGN_IN_WAIT;
        while Instant::now() < deadline && !self.cancel.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut socket, _)) => {
                    let _ = socket.set_nonblocking(false);
                    let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
                    let _ = socket.set_write_timeout(Some(Duration::from_secs(1)));
                    let mut buffer = [0; 4096];
                    let mut count = 0;
                    while count < buffer.len() && !buffer.get(..count).unwrap_or_default().contains(&b'\n') {
                        let Some(tail) = buffer.get_mut(count..) else { break };
                        match socket.read(tail) {
                            Ok(0) | Err(_) => break,
                            Ok(read) => count += read,
                        }
                    }
                    let text = std::str::from_utf8(buffer.get(..count).unwrap_or_default()).unwrap_or_default();
                    let Some(code) = callback_code(text, &state) else {
                        let _ = socket.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                        continue;
                    };
                    let result = request(agent, endpoints, "auth/exchange", &json!({"code": code, "verifier": verifier, "device": device}), None);
                    let html = done_page(result.is_ok());
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{html}",
                        html.len()
                    );
                    let _ = socket.write_all(response.as_bytes());
                    let reply = result.map_err(|_| DENIED)?;
                    let token = reply
                        .get("token")
                        .and_then(Value::as_str)
                        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                        .ok_or(DENIED)?;
                    let raw = reply.get("lease").and_then(Value::as_str).ok_or(DENIED)?;
                    return Ok((token.into(), raw.into()));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => return Err(DENIED),
            }
        }
        Err(TIMED_OUT)
    }
}

struct Endpoints {
    api: String,
    open: Opener,
}

/// The page the browser shows once ubotbuild.com hands the sign-in back to the app.
fn done_page(ok: bool) -> String {
    let (title, text, mark, colour) = if ok {
        ("Đã đăng nhập UbotCAD", "Bạn có thể đóng thẻ này và quay lại UbotCAD.", "✓", "#16a34a")
    } else {
        ("Chưa hoàn tất đăng nhập", "Hãy quay lại UbotCAD và bấm Đăng nhập lần nữa.", "!", "#d52328")
    };
    format!(
        r#"<!doctype html><html lang="vi"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>
:root{{color-scheme:light dark;--bg:#f3f5f9;--card:#fff;--text:#0f172a;--muted:#5b6475;--line:#e3e7ee}}
@media (prefers-color-scheme:dark){{:root{{--bg:#0b1220;--card:#121a2b;--text:#e7ecf5;--muted:#9aa4b6;--line:#243049}}}}
*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--text);font:16px/1.55 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;padding:16px}}
main{{width:min(440px,100%);background:var(--card);border:1px solid var(--line);border-radius:20px;padding:36px 28px;text-align:center;box-shadow:0 20px 50px -24px rgba(3,37,74,.35)}}
.mark{{width:64px;height:64px;margin:0 auto 18px;border-radius:50%;display:grid;place-items:center;font-size:32px;font-weight:700;color:#fff;background:{colour}}}
h1{{margin:0 0 8px;font-size:22px}}p{{margin:0;color:var(--muted)}}footer{{margin-top:24px;font-size:13px;color:var(--muted)}}
</style></head><body><main><div class="mark">{mark}</div><h1>{title}</h1><p>{text}</p><footer>UbotCAD · ubotbuild.com</footer></main><script>setTimeout(function(){{window.close()}},1500)</script></body></html>"#
    )
}

pub(crate) fn callback_code(request: &str, state: &str) -> Option<String> {
    let first = request.lines().next()?;
    let path = first.strip_prefix("GET /callback?")?.split_once(' ')?.0;
    let mut code = None;
    let mut matched = false;
    for part in path.split('&') {
        let (name, value) = part.split_once('=')?;
        match name {
            "code" if code.is_none() && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) => code = Some(value.to_owned()),
            "state" if !matched && value == state => matched = true,
            _ => return None,
        }
    }
    matched.then_some(code).flatten()
}

#[derive(Debug)]
pub(crate) enum Failure {
    Denied,
    Network,
}

fn request(agent: &ureq::Agent, endpoints: &Endpoints, path: &str, body: &Value, token: Option<&str>) -> Result<Value, Failure> {
    let url = format!("{}/{path}", endpoints.api);
    let mut request =
        agent.post(&url).header("Content-Type", "application/json").header("Accept", "application/json").header("Cache-Control", "no-store");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let response = match request.send(body.to_string().as_bytes()) {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(401 | 403)) => return Err(Failure::Denied),
        Err(_) => return Err(Failure::Network),
    };
    if response.status().as_u16() != 200 {
        return Err(Failure::Network);
    }
    let mut bytes = Vec::new();
    response.into_body().into_with_config().limit(65_536).reader().take(65_536).read_to_end(&mut bytes).map_err(|_| Failure::Network)?;
    serde_json::from_slice(&bytes).map_err(|_| Failure::Network)
}

fn random_hex(count: usize) -> Result<String, &'static str> {
    let mut bytes = vec![0; count];
    getrandom::fill(&mut bytes).map_err(|_| STORE_FAILED)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn apply_refresh(credentials: &mut Credentials, key: &[u8; 32], result: Result<Value, Failure>, wall: i64) -> &'static str {
    match result {
        Ok(reply) => match reply
            .get("lease")
            .and_then(Value::as_str)
            .and_then(|raw| lease::verify(raw, &credentials.device, key).ok().map(|lease| (raw.to_owned(), lease)))
        {
            Some((raw, lease)) => {
                credentials.lease = Some(raw);
                credentials.highwater = wall.max(lease.iat);
                SIGNED_IN
            }
            None => BAD_SIGNATURE,
        },
        Err(Failure::Denied) => {
            credentials.lease = None;
            REVOKED
        }
        Err(Failure::Network) => OFFLINE,
    }
}

/// Where the device credential is kept.
pub trait Store: Send {
    fn load(&self) -> Result<Option<Credentials>, &'static str>;
    fn save(&self, value: &Credentials) -> Result<(), &'static str>;
}

/// Windows Credential Manager.
#[cfg(windows)]
pub struct OsStore(keyring::Entry);

#[cfg(windows)]
impl OsStore {
    pub fn open() -> Result<Self, &'static str> {
        keyring::Entry::new("UbotCAD UbotBuild", "desktop-v1").map(Self).map_err(|_| STORE_FAILED)
    }
}

#[cfg(windows)]
impl Store for OsStore {
    fn load(&self) -> Result<Option<Credentials>, &'static str> {
        match self.0.get_password() {
            Ok(text) if text.len() <= 2400 => serde_json::from_str(&text).map(Some).map_err(|_| BAD_DEVICE),
            Err(keyring::Error::NoEntry) => Ok(None),
            _ => Err(STORE_FAILED),
        }
    }
    fn save(&self, value: &Credentials) -> Result<(), &'static str> {
        let text = serde_json::to_string(value).map_err(|_| STORE_FAILED)?;
        if text.len() > 2400 {
            return Err(STORE_FAILED);
        }
        self.0.set_password(&text).map_err(|_| STORE_FAILED)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::licence::lease::tests::{DEVICE, claims, signing_key, token};

    /// Credentials kept in memory, shared with the test.
    #[derive(Clone, Default)]
    pub(crate) struct MemoryStore(pub Arc<Mutex<Option<String>>>);

    impl Store for MemoryStore {
        fn load(&self) -> Result<Option<Credentials>, &'static str> {
            self.0.lock().unwrap().as_deref().map(|t| serde_json::from_str(t).map_err(|_| BAD_DEVICE)).transpose()
        }
        fn save(&self, value: &Credentials) -> Result<(), &'static str> {
            *self.0.lock().unwrap() = Some(serde_json::to_string(value).unwrap());
            Ok(())
        }
    }

    #[test]
    fn revocation_clears_the_cached_lease_but_network_failure_cannot_extend_it() {
        let mut c = Credentials { device: DEVICE.into(), token: Some("t".into()), lease: Some("cached".into()), highwater: 1000 };
        apply_refresh(&mut c, &[0; 32], Err(Failure::Network), 2000);
        assert_eq!((c.lease.as_deref(), c.highwater), (Some("cached"), 1000));
        assert_eq!(apply_refresh(&mut c, &[0; 32], Err(Failure::Denied), 2000), REVOKED);
        assert!(c.lease.is_none());
        apply_refresh(&mut c, &[0; 32], Err(Failure::Network), 3000);
        assert!(c.lease.is_none(), "going offline after a revocation does not bring the lease back");
    }

    #[test]
    fn a_renewed_lease_moves_the_high_water_mark() {
        let key = signing_key();
        let raw = token(&key, "ubotcad-lease+jwt", &claims(5000, 86_400));
        let mut c = Credentials { device: DEVICE.into(), token: Some("t".into()), lease: None, highwater: 1000 };
        assert_eq!(apply_refresh(&mut c, &key.verifying_key().to_bytes(), Ok(json!({"lease": raw})), 4000), SIGNED_IN);
        assert_eq!(c.highwater, 5000);
    }

    #[test]
    fn loopback_callback_requires_the_state_and_exactly_one_code() {
        let code = "a".repeat(64);
        assert_eq!(callback_code(&format!("GET /callback?code={code}&state=expected HTTP/1.1\r\n"), "expected"), Some(code.clone()));
        for path in [
            format!("GET /callback?code={code}&state=wrong HTTP/1.1"),
            format!("GET /callback?code={code}&code={code}&state=expected HTTP/1.1"),
            format!("GET /other?code={code}&state=expected HTTP/1.1"),
            "GET /callback?code=../../&state=expected HTTP/1.1".into(),
        ] {
            assert!(callback_code(&path, "expected").is_none());
        }
    }

    /// A stand-in for ubotbuild.com's desktop API, answering until the test ends.
    fn fake_ubotbuild(revoked: Arc<AtomicBool>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let key = signing_key();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                // Read the whole request: closing with unread body bytes resets the connection on Windows.
                let mut buf = Vec::new();
                let mut chunk = [0; 4096];
                while let Ok(n @ 1..) = stream.read(&mut chunk) {
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length =
                            head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)));
                        if body.len() >= length.unwrap_or(0) {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                let path = text.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let (status, body) = if revoked.load(Ordering::SeqCst) && path != "/license/logout" {
                    ("403 Forbidden", json!({"ok": false, "code": "REVOKED"}))
                } else {
                    let lease = token(&key, "ubotcad-lease+jwt", &claims(now(), 86_400));
                    match path.as_str() {
                        "/auth/exchange" => ("200 OK", json!({"ok": true, "token": "b".repeat(64), "lease": lease})),
                        "/license/refresh" => ("200 OK", json!({"ok": true, "lease": lease})),
                        _ => ("200 OK", json!({"ok": true})),
                    }
                };
                let body = body.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        api
    }

    /// The browser: ubotbuild.com shows its confirmation page, the user confirms, and the browser is sent to the loopback callback.
    fn confirming_browser() -> Opener {
        Arc::new(|url: &str| {
            let query = url.split_once('?').map(|(_, q)| q.to_owned()).ok_or("no query")?;
            let field = |name: &str| query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).map(str::to_owned);
            let (port, state) = (field("port").ok_or("no port")?, field("state").ok_or("no state")?);
            assert_eq!(field("device").as_deref(), Some(DEVICE));
            std::thread::spawn(move || {
                let mut socket = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
                write!(socket, "GET /callback?code={}&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", "c".repeat(64)).unwrap();
                let mut page = String::new();
                let _ = socket.read_to_string(&mut page);
                assert!(page.contains("Đã đăng nhập UbotCAD"), "{page}");
            });
            Ok(())
        })
    }

    fn wait_for(account: &Account, what: impl Fn(&View) -> bool) -> View {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let view = account.view();
            if what(&view) || Instant::now() > deadline {
                return view;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn signing_in_through_ubotbuild_enables_editing_until_revoked_or_signed_out() {
        let revoked = Arc::new(AtomicBool::new(false));
        let api = fake_ubotbuild(revoked.clone());
        let store = MemoryStore::default();
        let device = Credentials { device: DEVICE.into(), token: None, lease: None, highwater: 0 };
        store.save(&device).unwrap();
        let key = signing_key().verifying_key().to_bytes();
        let account = Account::start(Box::new(store.clone()), api, key, confirming_browser(), || {});
        let view = wait_for(&account, |v| v.ready);
        assert!(!view.allowed && !view.signed_in);

        account.sign_in();
        let view = wait_for(&account, |v| v.allowed);
        assert!(view.allowed && view.signed_in, "{view:?}");
        assert_eq!(view.name.as_deref(), Some("Nguyễn Văn A"));
        assert!(store.0.lock().unwrap().as_deref().is_some_and(|t| t.contains(&"b".repeat(64))), "the device credential is kept");

        revoked.store(true, Ordering::SeqCst);
        account.refresh();
        let view = wait_for(&account, |v| !v.allowed);
        assert_eq!((view.allowed, view.message), (false, REVOKED));

        revoked.store(false, Ordering::SeqCst);
        account.sign_in();
        assert!(wait_for(&account, |v| v.allowed).allowed);
        account.sign_out();
        let view = wait_for(&account, |v| !v.busy && v.message == SIGNED_OUT);
        assert!(!view.allowed && !view.signed_in);
        let forgotten = || !store.0.lock().unwrap().as_deref().unwrap_or_default().contains(&"b".repeat(64));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !forgotten() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(forgotten(), "signing out forgets the credential");
    }

    #[test]
    fn the_handoff_page_escapes_nothing_dynamic_and_closes_itself() {
        let page = done_page(true);
        assert!(page.contains("Đã đăng nhập UbotCAD") && page.contains("window.close"));
        assert!(done_page(false).contains("Chưa hoàn tất"));
    }
}
