//! Pairing with pi-core through the browser, as the ubotbuild.com sign-in does: the browser opens
//! pi-core's `/cad-link` page, the signed-in user confirms this computer, and pi-core sends the
//! browser to a loopback port of this app with a one-time code (random state, S256 PKCE), which
//! the app trades for its device token.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use cadcraft_ui_egui::picore::Problem;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::socket;
use super::token_store::{Device, TokenStore, valid_token};

/// How long the user has to confirm in the browser.
pub const WAIT: Duration = Duration::from_secs(600);
/// pi-core's limit on device names, in UTF-16 units (it checks them in JavaScript).
const MAX_NAME_UNITS: usize = 64;
const MAX_REPLY_BYTES: u64 = 65_536;

/// Opens a URL in the system browser.
pub type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Pairs this computer as `name` with the pi-core at `server` and keeps the token in `store`.
/// Blocks until the browser hands the code back, `wait` passes or `cancel` is set.
pub fn pair(server: &str, name: &str, open: &Opener, store: &dyn TokenStore, cancel: &AtomicBool, wait: Duration) -> Result<Device, Problem> {
    let server = server.trim().trim_end_matches('/');
    // The socket's rule: plain http only to this computer, where the token cannot be overheard.
    socket::ws_url(server).map_err(|_| Problem::Address)?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| Problem::NoPort)?;
    listener.set_nonblocking(true).map_err(|_| Problem::NoPort)?;
    let port = listener.local_addr().map_err(|_| Problem::NoPort)?.port();
    let state = random_hex(32)?;
    let verifier = random_hex(32)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    // pi-core revokes only the token this computer held; another server's token never goes there.
    let replaces = store.load().ok().flatten().filter(|device| device.server == server).map(|device| device.token);
    let name = encode(&device_name(name));
    open(&format!("{server}/cad-link?port={port}&state={state}&challenge={challenge}&name={name}")).map_err(|_| Problem::NoBrowser)?;
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline && !cancel.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut browser, _)) => {
                let Some(code) = callback_code(&request_line(&mut browser), &state) else {
                    let _ = browser.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                    continue;
                };
                let result = exchange(server, &code, &verifier, replaces.as_deref()).and_then(|device| {
                    store.save(&device).map_err(|e| {
                        log::error!("pi-core: the device token could not be kept: {e}");
                        Problem::Store
                    })?;
                    Ok(device)
                });
                let html = done_page(result.is_ok());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{html}",
                    html.len()
                );
                let _ = browser.write_all(response.as_bytes());
                return result;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return Err(Problem::NoPort),
        }
    }
    Err(Problem::TimedOut)
}

/// The first line of the browser's request, read with short timeouts so a silent client cannot hold pairing.
fn request_line(browser: &mut TcpStream) -> String {
    let _ = browser.set_nonblocking(false);
    let _ = browser.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = browser.set_write_timeout(Some(Duration::from_secs(1)));
    let mut buffer = [0; 4096];
    let mut count = 0;
    while count < buffer.len() && !buffer.get(..count).unwrap_or_default().contains(&b'\n') {
        let Some(tail) = buffer.get_mut(count..) else { break };
        match browser.read(tail) {
            Ok(0) | Err(_) => break,
            Ok(read) => count += read,
        }
    }
    String::from_utf8_lossy(buffer.get(..count).unwrap_or_default()).into_owned()
}

/// The code of `GET /callback?code=…&state=…` when `state` is ours and nothing else is there.
fn callback_code(request: &str, state: &str) -> Option<String> {
    let first = request.lines().next()?;
    let path = first.strip_prefix("GET /callback?")?.split_once(' ')?.0;
    let mut code = None;
    let mut matched = false;
    for part in path.split('&') {
        let (name, value) = part.split_once('=')?;
        match name {
            "code" if code.is_none() && value.len() == 43 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') => {
                code = Some(value.to_owned());
            }
            "state" if !matched && value == state => matched = true,
            _ => return None,
        }
    }
    matched.then_some(code).flatten()
}

/// `POST /api/cad-device/token`: the code, the verifier its challenge was made from, and the
/// token this pairing replaces (`null`: none, so other windows and computers stay paired).
fn exchange(server: &str, code: &str, verifier: &str, replaces: Option<&str>) -> Result<Device, Problem> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(server.starts_with("https://"))
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let response = agent
        .post(&format!("{server}/api/cad-device/token"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .header("Cache-Control", "no-store")
        .send(json!({"code": code, "verifier": verifier, "replaces": replaces}).to_string().as_bytes())
        .map_err(|e| {
            log::warn!("pi-core: the pairing code was not exchanged: {e}");
            Problem::Denied
        })?;
    if response.status().as_u16() != 200 {
        return Err(Problem::Denied);
    }
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(MAX_REPLY_BYTES)
        .reader()
        .take(MAX_REPLY_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| Problem::Denied)?;
    let reply: Value = serde_json::from_slice(&bytes).map_err(|_| Problem::Denied)?;
    let token = reply.get("token").and_then(Value::as_str).filter(|token| valid_token(token)).ok_or(Problem::Denied)?;
    let email = reply.get("email").and_then(Value::as_str).unwrap_or_default().chars().take(320).collect();
    Ok(Device { server: server.to_owned(), token: token.to_owned(), email })
}

/// `name`, or this computer's, cut to what pi-core accepts.
fn device_name(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { socket::computer_name() } else { name.to_owned() };
    let mut units = 0;
    name.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_NAME_UNITS
        })
        .collect()
}

/// Percent-encodes everything but RFC 3986's unreserved characters.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn random_hex(count: usize) -> Result<String, Problem> {
    let mut bytes = vec![0; count];
    getrandom::fill(&mut bytes).map_err(|_| Problem::NoPort)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The page the browser shows once pi-core hands the link back to the app.
fn done_page(ok: bool) -> String {
    let (title, text, mark, colour) = if ok {
        ("Đã kết nối UbotCAD với pi-core", "Trợ lý pi-core giờ có thể vẽ trong UbotCAD. Bạn có thể đóng thẻ này.", "✓", "#16a34a")
    } else {
        ("Chưa kết nối được UbotCAD", "Hãy quay lại UbotCAD và bấm Kết nối lần nữa.", "!", "#d52328")
    };
    format!(
        r#"<!doctype html><html lang="vi"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>
:root{{color-scheme:light dark;--bg:#f3f5f9;--card:#fff;--text:#0f172a;--muted:#5b6475;--line:#e3e7ee}}
@media (prefers-color-scheme:dark){{:root{{--bg:#0b1220;--card:#121a2b;--text:#e7ecf5;--muted:#9aa4b6;--line:#243049}}}}
*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--bg);color:var(--text);font:16px/1.55 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;padding:16px}}
main{{width:min(440px,100%);background:var(--card);border:1px solid var(--line);border-radius:20px;padding:36px 28px;text-align:center;box-shadow:0 20px 50px -24px rgba(3,37,74,.35)}}
.mark{{width:64px;height:64px;margin:0 auto 18px;border-radius:50%;display:grid;place-items:center;font-size:32px;font-weight:700;color:#fff;background:{colour}}}
h1{{margin:0 0 8px;font-size:22px}}p{{margin:0;color:var(--muted)}}footer{{margin-top:24px;font-size:13px;color:var(--muted)}}
</style></head><body><main><div class="mark">{mark}</div><h1>{title}</h1><p>{text}</p><footer>UbotCAD · pi-core</footer></main><script>setTimeout(function(){{window.close()}},1500)</script></body></html>"#
    )
}

#[cfg(test)]
mod tests;
