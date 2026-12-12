//! Files that do not fit a socket frame (PIH V06 B2c), off the egui thread: `open {name, url, size, sha256}` downloads
//! the file from the paired pi-core by its signed link before the open runs, and a large `save` goes up through the
//! B2 tus client ([`upload`]) and is answered with the upload's id. Both work in the app's temp folder; each temp file
//! is deleted when its work ends, whichever way.
//!
//! The deferred replies: a download hands its socket job back to the egui thread over a channel and wakes it
//! ([`Files::finished`], then [`super::Picore::drain`] runs the open); an upload answers on its own thread through the
//! socket's sender, as a `render` job does. Neither runs, nor answers, once pi-core gave up on the request
//! ([`Started::live`]).
//!
//! Every reply sent from here first settles the request in the window's [`Ledger`] (Master V3 receipts), and so does a
//! transfer that ends after pi-core gave up on its request. `progress` frames settle nothing.
//!
//! While a transfer runs, a watch thread sends `progress` through the socket's sender every [`Timing::progress`], so
//! neither the socket's own reply timeout nor pi-core's ends the request; at [`Timing::limit`] from when the request
//! arrived the watch stops the transfer and answers with an error itself ([`Watch`]).

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use cadcraft_engine::cmd::file::base64_decode;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::chat::upload::{self, Failure, HttpClient, UreqHttp};
use super::protocol::{ErrorCode, Reply, Request, SavedFile};
use super::receipts::{Ledger, Outcome};
use super::runner::{MAX_FILE_BYTES, OPEN_NAME_MAX_CHARS, error_result, outcome_of};
use super::socket::{self, Job, Started, ToSocket};

/// The largest file `open` downloads by link.
pub const MAX_LINK_BYTES: u64 = 2 << 30;
/// A save larger than this goes by upload, unless the request says `inline: true` or the file is an image.
pub const INLINE_SAVE_BYTES: u64 = 8 << 20;
/// The largest save that goes by upload.
pub const MAX_UPLOAD_BYTES: u64 = 2 << 30;
/// The formats a save may send by upload; images (png, svg) always go inline, as pi-core labels their bytes.
const UPLOAD_FORMATS: &[&str] = &["dwg", "dxf", "pdf", "xlsx", "docx"];
/// Where every signed device link points, on the paired server.
const LINK_PREFIX: &str = "/api/files/";
/// The app's temp folder for pi-core files, under the system's temp folder (also the chat's result files).
pub const TEMP_FOLDER: &str = "UbotCAD-picore";

pub const LINK_REFUSED: &str = "pi-core refused the file link (HTTP 403): it is invalid, has expired (links last 15 minutes) or was made for another computer. Open the file again.";
pub const TOO_LARGE_INLINE: &str = "The file is too large to send inline (over 50 MiB).";
const TOO_LARGE_UPLOAD: &str = "The file is larger than 2 GiB.";
pub const NOT_DOWNLOADED: &str = "The file was not downloaded; nothing was opened.";

pub const TRANSFER_STOPPED: &str = "The file transfer took longer than 15 minutes and was stopped.";
/// What the ledger is told of a save whose upload never started because pi-core gave up on it; no one reads it.
const NOT_UPLOADED: &str = "The saved file was not uploaded.";

/// How a transfer keeps its request alive, and for how long.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Between two `progress` frames; pi-core wants one at least every 20 s.
    pub progress: Duration,
    /// From when the request arrived to when its transfer gives up.
    pub limit: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { progress: Duration::from_secs(10), limit: socket::TRANSFER_LIMIT }
    }
}

/// A transfer's bytes so far, and whether it must stop (the limit passed, or pi-core gave up on its request).
#[derive(Debug, Default)]
pub struct Meter {
    done: AtomicU64,
    stop: AtomicBool,
}

impl Meter {
    fn set(&self, bytes: u64) {
        self.done.store(bytes, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// The bytes so far.
    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    /// Stops the transfer at its next piece.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// The request a transfer answers, and where its frames go.
#[derive(Clone, Debug)]
pub struct Requested {
    pub id: String,
    pub started: Started,
    pub arrived: Instant,
    pub to_socket: Sender<ToSocket>,
    /// What the reply says besides it (`res.drawing`, `edited`, `revision`).
    pub drawing: Option<String>,
    pub edited: Option<bool>,
    pub revision: Option<u64>,
    /// Live Draft v1: the request carried a `draft`, so its reply says the revision from protocol 4.
    pub draft: bool,
    /// Where the request's outcome is settled, for pi-core's `receipt` frames.
    pub ledger: Arc<Ledger>,
    /// Whether the request's own work already ran (a save, before its upload). False for an `open` waiting for its
    /// download: any reply from here is a failure before the open ran, so nothing changed.
    pub ran: bool,
}

impl Requested {
    pub fn of(job: &Job, to_socket: Sender<ToSocket>, ledger: Arc<Ledger>) -> Self {
        Requested {
            id: job.request.id.clone(),
            started: job.started(),
            arrived: job.arrived,
            to_socket,
            drawing: None,
            edited: None,
            revision: None,
            draft: false,
            ledger,
            ran: false,
        }
    }

    /// Settles what `reply` says became of the request, as a reply from the egui thread does.
    fn settle(&self, reply: &Reply) {
        let outcome = if self.ran { outcome_of(reply, self.edited) } else { Outcome::Refused };
        self.ledger.settle(&self.id, outcome, Instant::now());
    }

    /// Settled before the reply goes out, so a receipt asked after a lost reply finds it.
    fn reply(&self, reply: Reply) {
        self.settle(&reply);
        let id = self.id.clone();
        let _ = self.to_socket.send(ToSocket::Reply {
            id,
            reply,
            drawing: self.drawing.clone(),
            edited: self.edited,
            revision: self.revision,
            draft: self.draft,
        });
    }
}

/// A running transfer's watch: `progress` frames, and at the limit the transfer stopped and answered with an error.
/// Either the watch or the transfer answers the request, whichever claims it first.
struct Watch {
    meter: Arc<Meter>,
    claimed: Arc<AtomicBool>,
    /// Dropped to end the watch thread.
    stop: Option<Sender<()>>,
}

impl Watch {
    /// Says `progress` at once (the socket then waits for the transfer), then every `timing.progress`.
    fn start(requested: &Requested, total: u64, timing: Timing) -> Watch {
        let (meter, claimed) = (Arc::new(Meter::default()), Arc::new(AtomicBool::new(false)));
        let progress = move |requested: &Requested, bytes: u64| {
            let _ = requested.to_socket.send(ToSocket::Progress { id: requested.id.clone(), bytes, total });
        };
        progress(requested, 0);
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let (watched, meter_seen, claimed_seen) = (requested.clone(), meter.clone(), claimed.clone());
        let deadline = requested.arrived + timing.limit;
        let spawned = std::thread::Builder::new().name("picore-transfer-watch".into()).spawn(move || {
            loop {
                let wait = timing.progress.min(deadline.saturating_duration_since(Instant::now()));
                match stopped.recv_timeout(wait) {
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                }
                if !watched.started.live() {
                    meter_seen.stop.store(true, Ordering::SeqCst);
                    return;
                }
                if Instant::now() >= deadline {
                    meter_seen.stop.store(true, Ordering::SeqCst);
                    if claimed_seen.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                        watched.reply(Reply::Done { result: error_result(TRANSFER_STOPPED), file: None });
                    }
                    return;
                }
                progress(&watched, meter_seen.done.load(Ordering::Relaxed));
            }
        });
        if let Err(error) = spawned {
            log::error!("pi-core: the transfer watch did not start: {error}");
        }
        Watch { meter, claimed, stop: Some(stop) }
    }

    /// The transfer ended: the watch stops. False when the watch already answered, and the transfer's result goes.
    fn finish(mut self) -> bool {
        self.stop.take();
        self.claimed.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
}

/// The file link of an `open`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLink {
    /// A path on the paired server, `/api/files/<id>/signed?...`.
    pub url: String,
    pub size: u64,
    /// Lower-case hex.
    pub sha256: String,
}

/// The link of an `open {name, url, size, sha256}`: `Ok(None)` for any other request (an `open {name, data}` from an
/// older pi-core runs as it always did), `Err` with the `bad_request` message for a link that is never fetched.
pub fn open_link(request: &Request) -> Result<Option<OpenLink>, String> {
    let args = &request.arguments;
    if request.tool != "open" || args.get("url").is_none_or(Value::is_null) {
        return Ok(None);
    }
    let name = args.get("name").and_then(Value::as_str).unwrap_or("");
    if name.trim().is_empty() || name.chars().count() > OPEN_NAME_MAX_CHARS {
        return Err("The file name must have 1 to 255 characters.".to_owned());
    }
    let Some(url) = args.get("url").and_then(Value::as_str) else { return Err("`url` must be text.".to_owned()) };
    check_link(url).map_err(|()| LINK_NOT_HERE.to_owned())?;
    let Some(size) = args.get("size").and_then(Value::as_u64) else { return Err("`size` must be a non-negative integer.".to_owned()) };
    if size > MAX_LINK_BYTES {
        return Err("The file is larger than 2 GiB.".to_owned());
    }
    let sha256 = args.get("sha256").and_then(Value::as_str).filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    let Some(sha256) = sha256 else { return Err("`sha256` must be 64 hex digits.".to_owned()) };
    Ok(Some(OpenLink { url: url.to_owned(), size, sha256: sha256.to_ascii_lowercase() }))
}

const LINK_NOT_HERE: &str = "`url` must be a path on the paired pi-core starting with /api/files/.";

/// A link is a path on the paired server under `/api/files/`: never an address of its own (`https://…`, `//host`), never
/// a way out of that path (`..`, also percent-encoded), never a backslash, space or control character.
fn check_link(url: &str) -> Result<(), ()> {
    if !url.starts_with(LINK_PREFIX) || url.contains("..") || url.to_ascii_lowercase().contains("%2e") {
        return Err(());
    }
    if url.chars().any(|c| c == '\\' || c.is_whitespace() || c.is_control()) {
        return Err(());
    }
    Ok(())
}

/// The origin (`scheme://host[:port]`, lower case, without a default port) of an absolute `http(s)` address and the
/// path after it; `None` for anything else, or an address with a user name.
fn split_origin(url: &str) -> Option<(String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => ":443",
        "http" => ":80",
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.is_empty() || authority.contains(['@', '\\']) || authority.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let authority = authority.to_ascii_lowercase();
    let authority = authority.strip_suffix(default_port).unwrap_or(&authority);
    Some((format!("{scheme}://{authority}"), path))
}

/// The address to download a chat result file too large for the socket from, by the `url` pi-core sent with its
/// `SIZE_LIMIT` refusal: a path under `/api/files/` on the paired `server`, or an absolute address with the same origin
/// as `server` and such a path. `None` for any other link (another host, `//host`, another path), which is never
/// fetched.
pub fn result_link(url: &str, server: &str) -> Option<String> {
    let (origin, _) = split_origin(server.trim_end_matches('/'))?;
    let path = if url.starts_with('/') {
        url
    } else {
        let (link_origin, path) = split_origin(url)?;
        if link_origin != origin {
            return None;
        }
        path
    };
    check_link(path).ok()?;
    Some(format!("{origin}{path}"))
}

/// How a saved file of `bytes` in `format` goes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Inline,
    Upload,
    /// Over 50 MiB, and the request asked for the bytes inline.
    TooLargeInline,
    /// Over 50 MiB as an image, which never goes by upload.
    TooLargeImage,
    /// Over 2 GiB.
    TooLargeUpload,
}

pub fn save_route(format: &str, bytes: u64, inline: bool) -> Route {
    if !inline && UPLOAD_FORMATS.contains(&format) && bytes > INLINE_SAVE_BYTES {
        return if bytes > MAX_UPLOAD_BYTES { Route::TooLargeUpload } else { Route::Upload };
    }
    match (bytes > MAX_FILE_BYTES as u64, inline) {
        (false, _) => Route::Inline,
        (true, true) => Route::TooLargeInline,
        (true, false) => Route::TooLargeImage,
    }
}

/// The refusal of a save whose route is no route; `None` when it may go.
pub fn route_refusal(route: Route, too_large: &str) -> Option<String> {
    match route {
        Route::Inline | Route::Upload => None,
        Route::TooLargeInline => Some(TOO_LARGE_INLINE.to_owned()),
        Route::TooLargeImage => Some(too_large.to_owned()),
        Route::TooLargeUpload => Some(TOO_LARGE_UPLOAD.to_owned()),
    }
}

/// The size of base64 `data` once decoded, exactly for well-formed base64.
fn decoded_bytes(data: &str) -> u64 {
    let chars = data.bytes().filter(|b| !b.is_ascii_whitespace()).count() as u64;
    let padding = data.bytes().rev().filter(|b| !b.is_ascii_whitespace()).take_while(|&b| b == b'=').count() as u64;
    (chars.saturating_mul(3) / 4).saturating_sub(padding)
}

/// The extension of a saved file's name, in lower case.
fn format_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase()).unwrap_or_default()
}

/// A save's file to send by upload, taken from its reply.
#[derive(Debug)]
pub struct SaveUpload {
    pub name: String,
    /// base64, as the engine wrote it; decoded on the upload thread.
    pub data: String,
    pub result: Value,
}

/// The file of `request`'s reply when it goes by upload ([`save_route`]); else the reply, to send as it is.
pub fn split_upload(request: &Request, reply: Reply) -> Result<SaveUpload, Reply> {
    let Reply::Done { result, file: Some(file) } = reply else { return Err(reply) };
    let route = save_route(&format_of(&file.name), decoded_bytes(&file.data), request.inline);
    if request.tool != "save" || file.upload.is_some() || route != Route::Upload {
        return Err(Reply::Done { result, file: Some(file) });
    }
    Ok(SaveUpload { name: file.name, data: file.data, result })
}

/// A file in the app's temp folder, deleted when dropped.
#[derive(Debug)]
pub struct TempFile {
    path: PathBuf,
    /// Moved where it stays ([`TempFile::keep`]): not deleted.
    kept: bool,
}

impl TempFile {
    /// Moves the file to `to` (replacing a file there) and keeps it there.
    fn keep(mut self, to: &Path) -> std::io::Result<()> {
        std::fs::rename(&self.path, to)?;
        self.kept = true;
        Ok(())
    }

    /// A new empty file in `dir` (made if missing), open for writing.
    fn create(dir: &Path, extension: &str) -> std::io::Result<(TempFile, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        let mut salt = [0u8; 8];
        let _ = getrandom::fill(&mut salt);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("{}-{n}-{}.{extension}", std::process::id(), hex(&salt)));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        Ok((TempFile { path, kept: false }, file))
    }

    /// A new file in `dir` holding `bytes`.
    fn write(dir: &Path, extension: &str, bytes: &[u8]) -> std::io::Result<TempFile> {
        let (temp, mut file) = TempFile::create(dir, extension)?;
        let written = file.write_all(bytes).and_then(|()| file.flush());
        // Closed before `temp` may delete it.
        drop(file);
        written.map(|()| temp)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("pi-core: the temp file {} was not deleted: {error}", self.path.display());
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why a streamed `GET` ended without a whole answer.
enum StreamFailure {
    /// The temp file could not be made or written.
    Store(String),
    Stopped,
    /// More bytes came than announced.
    TooMuch,
    /// The connection failed.
    Connection,
}

/// A `GET` streamed to a temp file: the file, its length and SHA-256 (lower-case hex), the answer (its body empty
/// for a 200) and whether the file was flushed.
struct Streamed {
    temp: TempFile,
    got: u64,
    sha256: String,
    response: upload::HttpResponse,
    flushed: std::io::Result<()>,
}

/// `GET` of `url` with the device token, streamed to a temp file in `dir` while it is counted and hashed; stopped past
/// `size` bytes. A redirect is not followed; a failure leaves no file behind. `meter` hears the bytes so far, and stops
/// the download.
fn stream(url: &str, token: &str, size: u64, http: &dyn HttpClient, dir: &Path, meter: &Meter) -> Result<Streamed, StreamFailure> {
    let (temp, mut file) = TempFile::create(dir, "part").map_err(|e| StreamFailure::Store(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut got = 0u64;
    let mut stopped = None;
    let answer = http.get_streamed(url, &[("Authorization", format!("Bearer {token}"))], &mut |chunk| {
        got = got.saturating_add(chunk.len() as u64);
        meter.set(got.min(size));
        let why = if meter.stopped() {
            Some(StreamFailure::Stopped)
        } else if got > size {
            Some(StreamFailure::TooMuch)
        } else {
            hasher.update(chunk);
            file.write_all(chunk).err().map(|e| StreamFailure::Store(e.to_string()))
        };
        match why {
            Some(why) => {
                stopped = Some(why);
                Err("stopped".to_owned())
            }
            None => Ok(()),
        }
    });
    let flushed = file.flush();
    // Closed before `temp` may delete it.
    drop(file);
    match (stopped, answer) {
        (Some(why), _) => Err(why),
        (None, Err(error)) => {
            log::warn!("pi-core download: {error}");
            Err(StreamFailure::Connection)
        }
        (None, Ok(response)) => Ok(Streamed { temp, got, sha256: hex(&hasher.finalize()), response, flushed }),
    }
}

/// `GET` of `link` on `server` with the device token, streamed to a temp file in `dir` while it is counted and hashed;
/// the file only when it has exactly `size` bytes with that sha256. A redirect is not followed; any failure leaves no
/// file behind.
/// `meter` hears the bytes so far, and stops the download.
pub fn download(server: &str, token: &str, link: &OpenLink, http: &dyn HttpClient, dir: &Path, meter: &Meter) -> Result<TempFile, String> {
    let url = format!("{server}{}", link.url);
    let streamed = stream(&url, token, link.size, http, dir, meter).map_err(|failure| match failure {
        StreamFailure::Store(e) => format!("The file could not be stored for opening: {e}"),
        StreamFailure::Stopped => TRANSFER_STOPPED.to_owned(),
        StreamFailure::TooMuch => format!("pi-core sent more than the {} bytes it announced; nothing was opened.", link.size),
        StreamFailure::Connection => "The file could not be downloaded from pi-core (the connection failed); nothing was opened.".to_owned(),
    })?;
    match streamed.response.status {
        200 => {}
        403 => return Err(LINK_REFUSED.to_owned()),
        status => return Err(format!("pi-core did not send the file (HTTP {status}); nothing was opened.")),
    }
    streamed.flushed.map_err(|e| format!("The file could not be stored for opening: {e}"))?;
    if streamed.got != link.size {
        return Err(format!("The downloaded file has {} bytes, not the {} pi-core announced; nothing was opened.", streamed.got, link.size));
    }
    if streamed.sha256 != link.sha256 {
        return Err("The downloaded file does not match its sha256; nothing was opened.".to_owned());
    }
    Ok(streamed.temp)
}

/// Why a chat result file did not come down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultFailure {
    /// Its size or SHA-256 is not what pi-core announced.
    Mismatch,
    /// The link was refused (invalid or expired).
    Refused,
    Stopped,
    Failed(String),
}

/// A chat result file too large for the socket, downloaded from `url` (already checked by [`result_link`]) with the
/// device token into `to`'s folder, then moved to `to`: only when it has the `size` the chat announced and the answer's
/// `content-length`, and the SHA-256 of its `x-content-sha256` when pi-core sent one. Returns the file's SHA-256.
pub fn download_result(url: &str, token: &str, size: u64, http: &dyn HttpClient, to: &Path, meter: &Meter) -> Result<String, ResultFailure> {
    let dir = to.parent().ok_or_else(|| ResultFailure::Failed("no folder".to_owned()))?;
    let streamed = stream(url, token, size, http, dir, meter).map_err(|failure| match failure {
        StreamFailure::Store(e) => ResultFailure::Failed(e),
        StreamFailure::Stopped => ResultFailure::Stopped,
        StreamFailure::TooMuch => ResultFailure::Mismatch,
        StreamFailure::Connection => ResultFailure::Failed("connection".to_owned()),
    })?;
    match streamed.response.status {
        200 => {}
        403 => return Err(ResultFailure::Refused),
        status => return Err(ResultFailure::Failed(format!("HTTP {status}"))),
    }
    streamed.flushed.map_err(|e| ResultFailure::Failed(e.to_string()))?;
    let length = streamed.response.header("content-length").map(|length| length.trim().parse::<u64>());
    if streamed.got != size || length.is_some_and(|length| length != Ok(size)) {
        return Err(ResultFailure::Mismatch);
    }
    if streamed.response.header("x-content-sha256").is_some_and(|sha| !sha.trim().eq_ignore_ascii_case(&streamed.sha256)) {
        return Err(ResultFailure::Mismatch);
    }
    let sha256 = streamed.sha256.clone();
    streamed.temp.keep(to).map_err(|e| ResultFailure::Failed(e.to_string()))?;
    Ok(sha256)
}

/// The device a save's upload goes up as.
#[derive(Clone, Debug)]
pub struct Device {
    pub server: String,
    pub token: String,
    pub window: String,
}

/// On the upload thread: the saved bytes to a temp file in `dir`, up through tus as `session`'s with the device token
/// and window, then the reply `{name, upload}` with the tus upload's id from the `Location` of its creation. A failure
/// is an error reply, never the bytes inline. The temp file is gone either way. `meter` hears the bytes pi-core has,
/// and stops the upload (pi-core then drops it).
pub fn upload_saved(
    saved: SaveUpload,
    device: &Device,
    session: &str,
    dir: &Path,
    http: &dyn HttpClient,
    timing: &upload::Timing,
    meter: &Meter,
) -> Reply {
    let SaveUpload { name, data, result } = saved;
    let failed = |message: &str| Reply::Done { result: error_result(message), file: None };
    let Some(bytes) = base64_decode(&data) else { return Reply::refused(ErrorCode::Internal, "The saved file could not be read back.") };
    drop(data);
    let temp = match TempFile::write(dir, &format_of(&name), &bytes) {
        Ok(temp) => temp,
        Err(error) => return failed(&format!("The saved file could not be stored for upload: {error}")),
    };
    drop(bytes);
    let job = upload::Job {
        key: 0,
        server: device.server.clone(),
        token: device.token.clone(),
        path: temp.path().to_path_buf(),
        name: name.clone(),
        session_id: Some(session.to_owned()),
        agent_id: None,
        window: Some(device.window.clone()),
        timing: timing.clone(),
    };
    let outcome = upload::run_with_id(&job, http, &meter.stop, &mut |sent| meter.set(sent));
    drop(temp);
    match outcome {
        Ok((id, _)) => Reply::Done { result, file: Some(SavedFile::uploaded(name, id)) },
        Err(Failure::Failed(why)) => failed(&format!("The saved file could not be uploaded to pi-core: {why}")),
        Err(Failure::NotHere) => failed("The saved file could not be uploaded: this pi-core takes no uploads from this computer."),
        Err(Failure::Cancelled) => failed(TRANSFER_STOPPED),
    }
}

/// A download's end, for the egui thread.
type Fetched = (Box<Job>, Result<TempFile, String>);

/// Downloads and uploads of this window's requests.
pub struct Files {
    /// Tests answer as pi-core; `None` is the network.
    http: Option<Arc<dyn HttpClient>>,
    dir: PathBuf,
    upload_timing: upload::Timing,
    timing: Timing,
    to_app: Sender<Fetched>,
    from_threads: Receiver<Fetched>,
    wake: upload::Wake,
}

impl Files {
    pub fn new(wake: upload::Wake) -> Self {
        Self::with(None, std::env::temp_dir().join(TEMP_FOLDER), upload::Timing::default(), Timing::default(), wake)
    }

    pub fn with(http: Option<Arc<dyn HttpClient>>, dir: PathBuf, upload_timing: upload::Timing, timing: Timing, wake: upload::Wake) -> Self {
        let (to_app, from_threads) = std::sync::mpsc::channel();
        Files { http, dir, upload_timing, timing, to_app, from_threads, wake }
    }

    fn http(&self, server: &str, timeout: Duration) -> Arc<dyn HttpClient> {
        self.http.clone().unwrap_or_else(|| Arc::new(UreqHttp::new(server.starts_with("https://"), timeout)))
    }

    /// Downloads `link` for `job` on a thread of its own, its progress going to `to_socket`; the job comes back from
    /// [`Files::finished`] with the file, unless the limit passed first (the watch then answered). `Err` gives the job
    /// back with the reply to send now, when no thread could start.
    pub fn fetch(
        &self,
        server: &str,
        token: &str,
        link: OpenLink,
        job: Box<Job>,
        to_socket: Sender<ToSocket>,
        ledger: Arc<Ledger>,
    ) -> Result<(), (Box<Job>, Reply)> {
        let (server, token, dir, timing) = (server.to_owned(), token.to_owned(), self.dir.clone(), self.timing);
        let (http, to_app, wake) = (self.http(&server, timing.limit), self.to_app.clone(), self.wake.clone());
        // The job goes over a channel only once the thread exists, so a failed spawn keeps it.
        let (tx, rx) = std::sync::mpsc::channel::<Box<Job>>();
        let worker = std::thread::Builder::new().name("picore-download".into()).spawn(move || {
            let Ok(job) = rx.recv() else { return };
            // pi-core gave up on it while it waited: no request goes out for it.
            let outcome = if job.started().live() {
                let watch = Watch::start(&Requested::of(&job, to_socket, ledger), link.size, timing);
                let outcome = download(&server, &token, &link, http.as_ref(), &dir, &watch.meter);
                if !watch.finish() {
                    return;
                }
                outcome
            } else {
                Err(NOT_DOWNLOADED.to_owned())
            };
            let _ = to_app.send((job, outcome));
            wake();
        });
        match worker {
            Ok(_) => tx.send(job).map_err(|returned| (returned.0, failed_thread())),
            Err(error) => {
                log::error!("pi-core: the download thread did not start: {error}");
                Err((job, failed_thread()))
            }
        }
    }

    /// A download that ended since the last call.
    pub fn finished(&self) -> Option<Fetched> {
        self.from_threads.try_recv().ok()
    }

    /// Uploads `saved` on a thread of its own and answers `requested` from there; an error reply at once when no
    /// thread can start.
    pub fn upload(&self, device: Device, session: String, saved: SaveUpload, requested: Requested) {
        let http = self.http(&device.server, self.upload_timing.request);
        let (dir, upload_timing, timing) = (self.dir.clone(), self.upload_timing.clone(), self.timing);
        let (tx, rx) = std::sync::mpsc::channel::<(SaveUpload, Requested)>();
        let worker = std::thread::Builder::new().name("picore-save-upload".into()).spawn(move || {
            let Ok((saved, requested)) = rx.recv() else { return };
            // pi-core gave up on it while it waited: nothing goes up, and it ends as a save whose file never went.
            if !requested.started.live() {
                requested.settle(&Reply::Done { result: error_result(NOT_UPLOADED), file: None });
                return;
            }
            let watch = Watch::start(&requested, decoded_bytes(&saved.data), timing);
            let reply = upload_saved(saved, &device, &session, &dir, http.as_ref(), &upload_timing, &watch.meter);
            // Else the watch answered at the limit, and settled it.
            if watch.finish() {
                if requested.started.live() {
                    requested.reply(reply);
                } else {
                    // Its reply would go nowhere; what became of it still counts.
                    requested.settle(&reply);
                }
            }
        });
        if worker.is_ok() {
            let _ = tx.send((saved, requested));
            return;
        }
        log::error!("pi-core: the upload thread did not start");
        requested.reply(failed_thread());
    }
}

fn failed_thread() -> Reply {
    Reply::refused(ErrorCode::Internal, "UbotCAD could not start the file transfer; try again.")
}

#[cfg(test)]
mod tests;
