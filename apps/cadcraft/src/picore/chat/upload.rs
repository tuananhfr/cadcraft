//! A file for the next message, sent from disk to pi-core's tus endpoint `/api/uploads` with the device token (PIH V06
//! B2; the same client as `ubot-picore`'s `net::upload`): 8 MiB parts, so a large file never sits in memory or in one socket frame; after a network drop the upload
//! resumes where pi-core has it (`HEAD`); the sha256 of what was read is checked against the one pi-core stored. A
//! pi-core without device uploads (before V06) answers 401 or 404, and the app falls back to `files.upload` on the chat
//! socket for a file that fits it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Blocking HTTP; an error is text for the log. A trait so tests answer as pi-core would.
pub trait HttpClient: Send + Sync {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<HttpResponse, String>;

    /// A `GET` whose 200 body goes to `sink` a piece at a time as it arrives, never whole in memory (a file of up to
    /// 2 GiB); an error from `sink` stops the read and is returned. The answer's body is empty for a 200, else capped
    /// as [`HttpClient::send`] caps it. Here for clients that hold the whole body anyway (tests).
    fn get_streamed(&self, url: &str, headers: &[(&str, String)], sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<HttpResponse, String> {
        let response = self.send("GET", url, headers, None)?;
        if response.status != 200 {
            return Ok(response);
        }
        sink(&response.body)?;
        Ok(HttpResponse { body: Vec::new(), ..response })
    }
}

/// One answer, its body capped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// Names in lower case (tus reads `location` and `upload-offset`).
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    #[cfg(test)]
    pub fn new(status: u16, body: Vec<u8>) -> Self {
        HttpResponse { status, body, headers: Vec::new() }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

/// ureq with rustls, as the pairing uses; no redirects (the token stays with pi-core).
pub struct UreqHttp {
    agent: ureq::Agent,
}

/// The largest answer read (a file view, an error).
const MAX_ANSWER: u64 = 256 * 1024;

impl UreqHttp {
    /// `timeout` bounds each request: one part on a slow line takes a while.
    pub fn new(https_only: bool, timeout: Duration) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .build()
            .into();
        UreqHttp { agent }
    }
}

impl UreqHttp {
    fn call(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut builder = ureq::http::Request::builder().method(method).uri(url);
        for (name, value) in headers {
            builder = builder.header(*name, value.as_str());
        }
        let request = builder.body(body.map(<[u8]>::to_vec).unwrap_or_default()).map_err(|e| e.to_string())?;
        self.agent.run(request).map_err(|e| e.to_string())
    }
}

/// The status and headers of `response`, names in lower case, and its body capped at [`MAX_ANSWER`].
fn capped(response: ureq::http::Response<ureq::Body>) -> HttpResponse {
    let (status, headers) = status_and_headers(&response);
    let bytes = response.into_body().with_config().limit(MAX_ANSWER).read_to_vec().unwrap_or_default();
    HttpResponse { status, body: bytes, headers }
}

fn status_and_headers(response: &ureq::http::Response<ureq::Body>) -> (u16, Vec<(String, String)>) {
    let headers =
        response.headers().iter().filter_map(|(name, value)| Some((name.as_str().to_ascii_lowercase(), value.to_str().ok()?.to_owned()))).collect();
    (response.status().as_u16(), headers)
}

impl HttpClient for UreqHttp {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<HttpResponse, String> {
        self.call(method, url, headers, body).map(capped)
    }

    fn get_streamed(&self, url: &str, headers: &[(&str, String)], sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<HttpResponse, String> {
        let response = self.call("GET", url, headers, None)?;
        if response.status().as_u16() != 200 {
            return Ok(capped(response));
        }
        let (status, headers) = status_and_headers(&response);
        let mut reader = response.into_body().into_reader();
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let read = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            sink(buffer.get(..read).unwrap_or_default())?;
        }
        Ok(HttpResponse { status, body: Vec::new(), headers })
    }
}

/// How long one request may take; the waits before trying again after a drop.
#[derive(Clone, Debug)]
pub struct Timing {
    pub request: Duration,
    pub retry: Vec<Duration>,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { request: Duration::from_secs(300), retry: [1, 2, 5, 10, 30].into_iter().map(Duration::from_secs).collect() }
    }
}

impl Timing {
    fn retry_delay(&self, attempt: u32) -> Duration {
        let last = self.retry.len().saturating_sub(1);
        self.retry.get((attempt as usize).min(last)).copied().unwrap_or(Duration::from_secs(1))
    }
}

/// Called from the upload thread after each message for the app (`request_repaint`).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// One PATCH: pi-core's S3 part size, small enough to resend after a drop.
pub const PART_BYTES: usize = 8 * 1024 * 1024;
const UPLOADS_PATH: &str = "/api/uploads";
const TUS_VERSION: &str = "1.0.0";
/// Requests in a row that moved nothing before the upload gives up (each waits [`Timing::retry`] first).
const MAX_STALLS: u32 = 8;
/// `GET …/file` asked again while pi-core is still finishing the upload.
const MAX_FINISH_TRIES: u32 = 5;

pub const UPLOAD_LOST: &str = "Mất kết nối khi tải tệp lên; hãy thêm lại tệp.";
pub const UPLOAD_EXPIRED: &str = "Lần tải lên này đã hết hạn trên pi-core; hãy thêm lại tệp.";
pub const UPLOAD_CHANGED: &str = "Tệp đã thay đổi trong lúc tải lên; hãy thêm lại tệp.";
pub const UPLOAD_MISMATCH: &str = "Tệp trên pi-core không khớp với tệp trên máy (sha256); hãy thêm lại tệp.";
pub const UPLOAD_EMPTY: &str = "Tệp rỗng, không có gì để gửi.";
const UPLOAD_ODD: &str = "pi-core trả lời lạ khi nhận tệp.";

/// What one upload needs; [`run`] does it on the calling thread, [`start`] on a thread of its own.
#[derive(Clone, Debug)]
pub struct Job {
    /// The store's key of this upload.
    pub key: u64,
    /// pi-core's address, as the chat socket uses it (`https://…`, no trailing slash).
    pub server: String,
    pub token: String,
    pub path: PathBuf,
    pub name: String,
    pub session_id: Option<String>,
    pub agent_id: Option<String>,
    /// This UbotCAD window: pi-core reads its protocol to pick the panel's agent.
    pub window: Option<String>,
    pub timing: Timing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// This pi-core takes no uploads with a device token (before PIH V06).
    NotHere,
    /// Removed by the user: nothing to show.
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UploadMsg {
    /// Bytes pi-core has confirmed so far.
    Progress { key: u64, sent: u64 },
    /// pi-core's file (`{id, name, mime, size, extractStatus, sha256}`), or why there is none.
    Done { key: u64, outcome: Result<Value, Failure> },
}

/// Runs `job` on a thread of its own; `cancel` stops it (the part on the wire finishes) and drops the upload on pi-core.
pub fn start(job: Job, http: Arc<dyn HttpClient>, to_app: Sender<UploadMsg>, cancel: Arc<AtomicBool>, wake: Wake) -> Result<(), String> {
    std::thread::Builder::new()
        .name("picore-upload".into())
        .spawn(move || {
            let key = job.key;
            let tell = |message: UploadMsg| {
                let _ = to_app.send(message);
                wake();
            };
            let outcome = run(&job, http.as_ref(), &cancel, &mut |sent| tell(UploadMsg::Progress { key, sent }));
            tell(UploadMsg::Done { key, outcome });
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Sends `job`'s file; `progress` hears the bytes pi-core has after each part.
pub fn run(job: &Job, http: &dyn HttpClient, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Value, Failure> {
    run_with_id(job, http, cancel, progress).map(|(_, file)| file)
}

/// [`run`], also returning the tus upload's id, as `POST` gave it in `Location` (a save answered by upload names it,
/// PIH V06 B2c).
pub fn run_with_id(job: &Job, http: &dyn HttpClient, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(String, Value), Failure> {
    let unreadable = |e: std::io::Error| Failure::Failed(format!("Không đọc được {}: {e}", job.name));
    let mut file = File::open(&job.path).map_err(unreadable)?;
    let size = file.metadata().map_err(unreadable)?.len();
    if size == 0 {
        return Err(Failure::Failed(UPLOAD_EMPTY.to_owned()));
    }
    let id = create(job, http, size)?;
    let upload = Upload { job, http, id: &id, cancel };
    let sent = upload.send_parts(&mut file, size, progress);
    let digest = match sent {
        Ok(digest) => digest,
        Err(failure) => {
            if failure == Failure::Cancelled {
                upload.drop_upload();
            }
            return Err(failure);
        }
    };
    upload.finish(&digest).map(|file| (id.clone(), file))
}

fn auth(job: &Job) -> (&'static str, String) {
    ("Authorization", format!("Bearer {}", job.token))
}

fn tus() -> (&'static str, String) {
    ("Tus-Resumable", TUS_VERSION.to_owned())
}

/// The tus `Upload-Metadata` value: `key base64,key base64`.
fn metadata(job: &Job) -> String {
    let mut fields = vec![("filename", job.name.as_str())];
    if let Some(id) = job.session_id.as_deref().filter(|id| !id.is_empty()) {
        fields.push(("sessionId", id));
    }
    if let Some(id) = job.agent_id.as_deref().filter(|id| !id.is_empty()) {
        fields.push(("agentId", id));
    }
    if let Some(id) = job.window.as_deref().filter(|id| !id.is_empty()) {
        fields.push(("window", id));
    }
    fields.iter().map(|(key, value)| format!("{key} {}", STANDARD.encode(value))).collect::<Vec<_>>().join(",")
}

/// pi-core's own words for a refusal (`{error: {message}}`), else `fallback`.
fn refusal(response: &HttpResponse, fallback: &str) -> String {
    serde_json::from_slice::<Value>(&response.body)
        .ok()
        .and_then(|body| body.pointer("/error/message").and_then(Value::as_str).map(str::to_owned))
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// A refusal pi-core says in Vietnamese for the person (too large, type, too many); its other words are for logs.
fn refused(response: &HttpResponse) -> Failure {
    match response.status {
        413 | 415 | 429 => Failure::Failed(refusal(response, UPLOAD_ODD)),
        status => {
            log::warn!("pi-core upload refused: HTTP {status} {}", refusal(response, ""));
            Failure::Failed(format!("pi-core không nhận tệp (HTTP {status})."))
        }
    }
}

/// `POST /api/uploads`: the upload's id from `Location` (only its last segment: the token never goes to a host
/// pi-core names).
fn create(job: &Job, http: &dyn HttpClient, size: u64) -> Result<String, Failure> {
    let url = format!("{}{UPLOADS_PATH}", job.server);
    let headers = [auth(job), tus(), ("Upload-Length", size.to_string()), ("Upload-Metadata", metadata(job))];
    let response = http.send("POST", &url, &headers, None).map_err(|e| {
        log::warn!("pi-core upload: {e}");
        Failure::Failed(UPLOAD_LOST.to_owned())
    })?;
    match response.status {
        201 => response
            .header("location")
            .and_then(|location| location.split(['?', '#']).next())
            .and_then(|location| location.trim_end_matches('/').rsplit('/').next())
            .filter(|id| is_upload_id(id))
            .map(str::to_owned)
            .ok_or_else(|| Failure::Failed(UPLOAD_ODD.to_owned())),
        401 | 404 | 405 => Err(Failure::NotHere),
        _ => Err(refused(&response)),
    }
}

/// A uuid, as pi-core makes them.
fn is_upload_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

struct Upload<'a> {
    job: &'a Job,
    http: &'a dyn HttpClient,
    id: &'a str,
    cancel: &'a AtomicBool,
}

/// The sha256 of the file's first `hashed` bytes.
struct Hashed {
    hasher: Sha256,
    hashed: u64,
}

impl Upload<'_> {
    fn url(&self) -> String {
        format!("{}{UPLOADS_PATH}/{}", self.job.server, self.id)
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Waits `delay`, or less if the upload is removed meanwhile.
    fn wait(&self, delay: Duration) -> Result<(), Failure> {
        let until = Instant::now() + delay;
        while Instant::now() < until {
            if self.cancelled() {
                return Err(Failure::Cancelled);
            }
            std::thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(50)));
        }
        if self.cancelled() { Err(Failure::Cancelled) } else { Ok(()) }
    }

    /// The parts from where pi-core is up to the end; the sha256 of the whole file.
    fn send_parts(&self, file: &mut File, size: u64, progress: &mut dyn FnMut(u64)) -> Result<String, Failure> {
        let changed = |_| Failure::Failed(UPLOAD_CHANGED.to_owned());
        let mut hashed = Hashed { hasher: Sha256::new(), hashed: 0 };
        let mut part = Vec::with_capacity(PART_BYTES);
        let mut offset = 0u64;
        let mut stalls = 0u32;
        while offset < size {
            if self.cancelled() {
                return Err(Failure::Cancelled);
            }
            hash_up_to(file, &mut hashed, offset).map_err(changed)?;
            let length = usize::try_from((size - offset).min(PART_BYTES as u64)).unwrap_or(PART_BYTES);
            read_part(file, offset, length, &mut part).map_err(changed)?;
            let headers =
                [auth(self.job), tus(), ("Upload-Offset", offset.to_string()), ("Content-Type", "application/offset+octet-stream".to_owned())];
            let answer = self.http.send("PATCH", &self.url(), &headers, Some(&part));
            match answer {
                Ok(response) if response.status == 204 => {
                    let now = response.header("upload-offset").and_then(|o| o.trim().parse::<u64>().ok());
                    match now {
                        Some(now) if now == offset + part.len() as u64 => {
                            hashed.hasher.update(&part);
                            hashed.hashed = now;
                            offset = now;
                        }
                        // pi-core has another offset than this part's end: go by what it has.
                        Some(now) if now <= size => offset = now,
                        _ => return Err(Failure::Failed(UPLOAD_ODD.to_owned())),
                    }
                    stalls = 0;
                    progress(offset);
                    continue;
                }
                Ok(response) if matches!(response.status, 404 | 410) => return Err(Failure::Failed(UPLOAD_EXPIRED.to_owned())),
                // 409: offsets disagree (a part pi-core took whose answer was lost); 423: still locked by that part;
                // 5xx and no answer: the network or pi-core.
                Ok(response) if matches!(response.status, 409 | 423 | 460) || response.status >= 500 => {
                    log::warn!("pi-core upload: PATCH answered {}", response.status);
                }
                Ok(response) => return Err(refused(&response)),
                Err(error) => log::warn!("pi-core upload: {error}"),
            }
            stalls += 1;
            if stalls > MAX_STALLS {
                return Err(Failure::Failed(UPLOAD_LOST.to_owned()));
            }
            self.wait(self.job.timing.retry_delay(stalls - 1))?;
            if let Some(now) = self.offset()? {
                if now > size {
                    return Err(Failure::Failed(UPLOAD_ODD.to_owned()));
                }
                offset = now;
            }
        }
        hash_up_to(file, &mut hashed, size).map_err(changed)?;
        Ok(hex(&hashed.hasher.finalize()))
    }

    /// Where pi-core is (`HEAD`); `None` when it did not say (the next PATCH asks again).
    fn offset(&self) -> Result<Option<u64>, Failure> {
        let response = match self.http.send("HEAD", &self.url(), &[auth(self.job), tus()], None) {
            Ok(response) => response,
            Err(error) => {
                log::warn!("pi-core upload: {error}");
                return Ok(None);
            }
        };
        match response.status {
            200 | 204 => Ok(response.header("upload-offset").and_then(|o| o.trim().parse::<u64>().ok())),
            404 | 410 => Err(Failure::Failed(UPLOAD_EXPIRED.to_owned())),
            _ => Ok(None),
        }
    }

    /// `GET …/file`: pi-core's file once it has the whole upload, checked against `digest`.
    fn finish(&self, digest: &str) -> Result<Value, Failure> {
        let url = format!("{}/file", self.url());
        let mut tries = 0u32;
        loop {
            let answer = self.http.send("GET", &url, &[auth(self.job)], None);
            let retry = match &answer {
                Ok(response) if response.status == 200 => {
                    let file: Value = serde_json::from_slice(&response.body).map_err(|_| Failure::Failed(UPLOAD_ODD.to_owned()))?;
                    return match file.get("sha256").and_then(Value::as_str) {
                        Some(theirs) if !theirs.eq_ignore_ascii_case(digest) => Err(Failure::Failed(UPLOAD_MISMATCH.to_owned())),
                        _ => Ok(file),
                    };
                }
                Ok(response) if response.status == 409 || response.status >= 500 => true,
                Ok(response) if matches!(response.status, 404 | 410) => return Err(Failure::Failed(UPLOAD_EXPIRED.to_owned())),
                Ok(response) => return Err(refused(response)),
                Err(error) => {
                    log::warn!("pi-core upload: {error}");
                    true
                }
            };
            tries += 1;
            if !retry || tries >= MAX_FINISH_TRIES {
                return Err(Failure::Failed(UPLOAD_LOST.to_owned()));
            }
            self.wait(self.job.timing.retry_delay(tries - 1))?;
        }
    }

    /// The person removed the file: pi-core forgets the partial upload (best effort; its sweep drops it anyway).
    fn drop_upload(&self) {
        if let Err(error) = self.http.send("DELETE", &self.url(), &[auth(self.job), tus()], None) {
            log::warn!("pi-core upload: {error}");
        }
    }
}

/// Reads the file's bytes `offset..offset + length` into `part`; a file now shorter than that is an error.
fn read_part(file: &mut File, offset: u64, length: usize, part: &mut Vec<u8>) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    part.clear();
    part.resize(length, 0);
    file.read_exact(part)
}

/// Brings `hashed` to the file's first `offset` bytes (after pi-core took bytes whose answer was lost, or, never in
/// practice, lost some).
fn hash_up_to(file: &mut File, hashed: &mut Hashed, offset: u64) -> std::io::Result<()> {
    if hashed.hashed == offset {
        return Ok(());
    }
    if hashed.hashed > offset {
        *hashed = Hashed { hasher: Sha256::new(), hashed: 0 };
    }
    file.seek(SeekFrom::Start(hashed.hashed))?;
    let mut rest = (&mut *file).take(offset - hashed.hashed);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = rest.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hashed.hasher.update(buffer.get(..read).unwrap_or_default());
        hashed.hashed += read as u64;
    }
    if hashed.hashed == offset { Ok(()) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests;
