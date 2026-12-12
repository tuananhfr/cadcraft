//! Open by link and save by upload against a fake pi-core (file links and tus in memory, as `chat/upload/tests.rs`
//! does), and through [`Picore::drain`] against a local WebSocket, so the replies are seen to come later.

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::base64_encode;
use cadcraft_ui_egui::{CadApp, Services};
use serde_json::json;
use tungstenite::{Message, WebSocket};

use super::*;
use crate::picore::Picore;
use crate::picore::chat::upload::HttpResponse;
use crate::picore::drawing_ref::window_id;
use crate::picore::protocol::PROTOCOL_6;
use crate::picore::runner::Runner;
use crate::picore::socket;

const TOKEN: &str = "device-tok-1";
const SERVER: &str = "https://pi.example.vn";
const UPLOAD_ID: &str = "0b5f2c3e-8d7a-4c11-9f00-1234567890ab";
const LINK: &str = "/api/files/f-1/signed?org=o-1&exp=1796359245&aud=device%3Ad-1&sig=AbC_d-9";

/// Method, URL and headers (names in lower case) of one request.
type Call = (String, String, Vec<(String, String)>);

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    /// What `GET /api/files/…` serves.
    file: Vec<u8>,
    /// Its answer instead of 200 and the file.
    file_answer: Option<(u16, Vec<(&'static str, String)>)>,
    /// The headers of its 200 (`content-length`, `x-content-sha256`).
    file_headers: Vec<(&'static str, String)>,
    /// The `POST /api/uploads` answer instead of 201.
    refuse_upload: Option<u16>,
    length: u64,
    metadata: HashMap<String, String>,
    uploaded: Vec<u8>,
    /// A slow line: the file comes down in four pieces this far apart, and each PATCH takes this long.
    slow: Option<Duration>,
}

/// pi-core as a desktop app meets it: signed file links and `/api/uploads`, both with the device token only.
#[derive(Default)]
struct Pi(Mutex<State>);

fn answer(status: u16, headers: &[(&str, String)], body: Vec<u8>) -> Result<HttpResponse, String> {
    let mut response = HttpResponse::new(status, body);
    response.headers = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
    Ok(response)
}

impl HttpClient for Pi {
    fn get_streamed(&self, url: &str, headers: &[(&str, String)], sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<HttpResponse, String> {
        let slow = self.0.lock().unwrap().slow;
        let response = self.send("GET", url, headers, None)?;
        if response.status != 200 {
            return Ok(response);
        }
        for piece in response.body.chunks(response.body.len().div_ceil(4).max(1)) {
            if let Some(slow) = slow {
                std::thread::sleep(slow);
            }
            sink(piece)?;
        }
        Ok(HttpResponse { body: Vec::new(), ..response })
    }

    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<HttpResponse, String> {
        let slow = self.0.lock().unwrap().slow;
        if method == "PATCH"
            && let Some(slow) = slow
        {
            std::thread::sleep(slow);
        }
        let mut s = self.0.lock().unwrap();
        let headers: Vec<(String, String)> = headers.iter().map(|(n, v)| (n.to_ascii_lowercase(), v.clone())).collect();
        s.calls.push((method.to_owned(), url.to_owned(), headers.clone()));
        let header = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        assert_eq!(header("authorization"), Some(format!("Bearer {TOKEN}")), "{method} {url}");
        assert!(header("origin").is_none(), "no Origin: pi-core refuses a link fetched with one");
        let path = url.find("/api/").map_or(url, |at| &url[at..]);
        let upload = format!("/api/uploads/{UPLOAD_ID}");
        match (method, path) {
            ("GET", p) if p.starts_with("/api/files/") => match s.file_answer.clone() {
                Some((status, headers)) => answer(status, &headers, Vec::new()),
                None => answer(200, &s.file_headers, s.file.clone()),
            },
            ("POST", "/api/uploads") => {
                if let Some(status) = s.refuse_upload {
                    return answer(status, &[], br#"{"error":{"code":"x","message":"Server error"}}"#.to_vec());
                }
                s.length = header("upload-length").unwrap().parse().unwrap();
                s.metadata = header("upload-metadata")
                    .unwrap()
                    .split(',')
                    .map(|pair| {
                        let (key, value) = pair.split_once(' ').unwrap();
                        (key.to_owned(), String::from_utf8(STANDARD.decode(value).unwrap()).unwrap())
                    })
                    .collect();
                answer(201, &[("location", format!("/api/uploads/{UPLOAD_ID}"))], Vec::new())
            }
            ("PATCH", p) if p == upload => {
                let offset: u64 = header("upload-offset").unwrap().parse().unwrap();
                assert_eq!(offset, s.uploaded.len() as u64);
                s.uploaded.extend_from_slice(body.unwrap());
                answer(204, &[("upload-offset", s.uploaded.len().to_string())], Vec::new())
            }
            ("GET", p) if p == format!("{upload}/file") => {
                let sha256 = hex(&Sha256::digest(&s.uploaded));
                let file = json!({"id": "f-9", "name": s.metadata["filename"], "size": s.length, "sha256": sha256});
                answer(200, &[], file.to_string().into_bytes())
            }
            _ => answer(404, &[], Vec::new()),
        }
    }
}

impl Pi {
    fn serving(file: Vec<u8>) -> Arc<Pi> {
        let pi = Pi::default();
        pi.0.lock().unwrap().file = file;
        Arc::new(pi)
    }

    fn calls(&self) -> Vec<Call> {
        self.0.lock().unwrap().calls.clone()
    }
}

/// An empty folder of its own for one test's temp files.
fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ubotcad-picore-files-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn left_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default()
}

fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn link_to(bytes: &[u8]) -> OpenLink {
    OpenLink { url: LINK.to_owned(), size: bytes.len() as u64, sha256: sha(bytes) }
}

fn request(tool: &str, arguments: Value, inline: bool) -> Request {
    Request {
        id: "r1".into(),
        session: "web:1:s1".into(),
        tool: tool.into(),
        arguments,
        drawing: None,
        background: false,
        turn: None,
        confirm: Vec::new(),
        drawing_key: None,
        check: None,
        expected_revision: None,
        draft: None,
        inline,
    }
}

fn dxf_with_circle() -> Vec<u8> {
    crate::install_io();
    let mut session = Session::new();
    session.new_drawing(true);
    session.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
    let data = session.execute("document.bytes", &json!({"format": "dxf"})).unwrap()["data"].as_str().unwrap().to_owned();
    base64_decode(&data).unwrap()
}

fn app() -> CadApp {
    crate::install_io();
    let mut app = CadApp::new(Session::new(), Services::default());
    app.session.new_drawing(true);
    app
}

fn texts(reply: &Reply) -> String {
    let Reply::Done { result, .. } = reply else { panic!("refused: {reply:?}") };
    result["content"].as_array().unwrap().iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n")
}

fn is_error(reply: &Reply) -> bool {
    matches!(reply, Reply::Done { result, file: None } if result["isError"] == true)
}

// --- Open by link -------------------------------------------------------------------------------------------------

#[test]
fn a_download_sends_the_bearer_without_origin_and_keeps_the_file() {
    let dir = folder("download");
    let bytes = dxf_with_circle();
    let pi = Pi::serving(bytes.clone());
    let file = download(SERVER, TOKEN, &link_to(&bytes), pi.as_ref(), &dir, &Meter::default()).unwrap();
    assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
    assert!(file.path().starts_with(&dir));
    let calls = pi.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].0.as_str(), calls[0].1.as_str()), ("GET", format!("{SERVER}{LINK}").as_str()), "joined to the paired server");
    let path = file.path().to_path_buf();
    drop(file);
    assert!(!path.exists(), "the temp file goes with its holder");
}

#[test]
fn a_sha256_mismatch_is_an_error_and_deletes_the_temp_file() {
    let dir = folder("sha-mismatch");
    let bytes = dxf_with_circle();
    let pi = Pi::serving(bytes.clone());
    let link = OpenLink { sha256: "00".repeat(32), ..link_to(&bytes) };
    let error = download(SERVER, TOKEN, &link, pi.as_ref(), &dir, &Meter::default()).unwrap_err();
    assert_eq!(error, "The downloaded file does not match its sha256; nothing was opened.");
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());
}

#[test]
fn a_size_mismatch_is_an_error_and_more_bytes_than_announced_stop_the_read() {
    let dir = folder("size-mismatch");
    let bytes = dxf_with_circle();
    let pi = Pi::serving(bytes.clone());
    let short = OpenLink { size: bytes.len() as u64 - 1, ..link_to(&bytes) };
    let error = download(SERVER, TOKEN, &short, pi.as_ref(), &dir, &Meter::default()).unwrap_err();
    assert!(error.starts_with("pi-core sent more than the"), "{error}");
    let long = OpenLink { size: bytes.len() as u64 + 1, ..link_to(&bytes) };
    let error = download(SERVER, TOKEN, &long, pi.as_ref(), &dir, &Meter::default()).unwrap_err();
    assert!(error.starts_with("The downloaded file has"), "{error}");
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());
}

#[test]
fn a_302_is_not_followed() {
    let dir = folder("redirect");
    let pi = Pi::serving(Vec::new());
    pi.0.lock().unwrap().file_answer = Some((302, vec![("location", "https://elsewhere.example/f".to_owned())]));
    let error = download(SERVER, TOKEN, &link_to(b"x"), pi.as_ref(), &dir, &Meter::default()).unwrap_err();
    assert_eq!(error, "pi-core did not send the file (HTTP 302); nothing was opened.");
    assert_eq!(pi.calls().len(), 1, "the token never goes where a redirect points");
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());
}

#[test]
fn a_403_says_the_link_is_invalid() {
    let dir = folder("forbidden");
    let pi = Pi::serving(Vec::new());
    pi.0.lock().unwrap().file_answer = Some((403, Vec::new()));
    assert_eq!(download(SERVER, TOKEN, &link_to(b"x"), pi.as_ref(), &dir, &Meter::default()).unwrap_err(), LINK_REFUSED);
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());
}

fn open_args(url: &str, size: u64) -> Value {
    json!({"name": "Mặt bằng.dxf", "url": url, "size": size, "sha256": "ab".repeat(32)})
}

#[test]
fn only_a_path_under_api_files_on_the_paired_server_is_a_link() {
    assert_eq!(open_link(&request("open", open_args(LINK, 10), false)).unwrap().map(|link| link.url), Some(LINK.to_owned()));
    for url in [
        "https://evil.example/api/files/f-1/signed?sig=x",
        "//evil.example/api/files/f-1/signed",
        "http:/api/files/f-1",
        "/api/files/../uploads/x",
        "/api/files/f-1/signed?x=/../../y",
        "/api/files/%2E%2E/admin",
        "/api/files\\f-1",
        "/api/filesx/f-1",
        "/api/uploads/f-1",
        "api/files/f-1",
        "/api/files/f 1",
    ] {
        assert!(open_link(&request("open", open_args(url, 10), false)).is_err(), "{url}");
    }
    let over = open_link(&request("open", open_args(LINK, MAX_LINK_BYTES + 1), false));
    assert_eq!(over, Err("The file is larger than 2 GiB.".to_owned()));
    assert!(open_link(&request("open", open_args(LINK, MAX_LINK_BYTES), false)).unwrap().is_some(), "2 GiB itself is fine");
    let no_hash = json!({"name": "a.dxf", "url": LINK, "size": 1, "sha256": "xyz"});
    assert!(open_link(&request("open", no_hash, false)).is_err());
    assert_eq!(open_link(&request("open", json!({"name": "a.dxf", "data": "QQ=="}), false)), Ok(None), "the base64 open of an older pi-core");
    assert_eq!(open_link(&request("render", json!({"url": LINK}), false)), Ok(None));
}

#[test]
fn a_request_pi_core_gave_up_on_is_not_downloaded() {
    let dir = folder("gave-up");
    let pi = Pi::serving(b"abc".to_vec());
    let files = Files::with(Some(pi.clone()), dir.clone(), upload::Timing::default(), Timing::default(), Arc::new(|| {}));
    let job = Job::running(request("open", open_args(LINK, 3), false), PROTOCOL_6);
    job.started().drop_it();
    let (to_socket, _frames) = std::sync::mpsc::channel();
    assert!(files.fetch(SERVER, TOKEN, link_to(b"abc"), job, to_socket, Arc::default()).is_ok());
    let until = Instant::now() + Duration::from_secs(10);
    let (_, outcome) = loop {
        if let Some(done) = files.finished() {
            break done;
        }
        assert!(Instant::now() < until, "the download thread never answered");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(outcome.is_err());
    assert!(pi.calls().is_empty());
}

#[test]
fn a_save_pi_core_gave_up_on_uploads_nothing_and_still_settles() {
    let dir = folder("save-gave-up");
    let pi = Pi::serving(Vec::new());
    let files = Files::with(Some(pi.clone()), dir.clone(), fast_upload(), Timing::default(), Arc::new(|| {}));
    let job = Job::running(request("save", json!({}), false), PROTOCOL_6);
    job.started().drop_it();
    let (to_socket, frames) = std::sync::mpsc::channel();
    let ledger = Arc::new(Ledger::default());
    // The save ran and changed nothing (protocol 5 and later say `edited: false`); its file never goes up.
    let requested = Requested { edited: Some(false), ran: true, ..Requested::of(&job, to_socket, ledger.clone()) };
    let saved = SaveUpload { name: "a.pdf".into(), data: base64_encode(&vec![1u8; OVER_INLINE]), result: json!({"content": []}) };
    files.upload(device(), "web:1:s1".into(), saved, requested);
    let until = Instant::now() + Duration::from_secs(10);
    while ledger.outcome(&job.request.id) == Outcome::Unknown {
        assert!(Instant::now() < until, "the upload thread never settled it");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ledger.outcome(&job.request.id), Outcome::Refused);
    assert!(frames.try_recv().is_err(), "no reply and no progress for a request pi-core gave up on");
    assert!(pi.calls().is_empty());
}

#[test]
fn a_transfer_reply_settles_its_request() {
    let (to_socket, frames) = std::sync::mpsc::channel();
    let ledger = Arc::new(Ledger::default());
    let job = Job::running(request("save", json!({}), false), PROTOCOL_6);
    let id = job.request.id.clone();
    let failed = || Reply::Done { result: error_result(TRANSFER_STOPPED), file: None };
    // A save that ran: its reply says what became of it, as one from the egui thread.
    let save = Requested { edited: Some(false), ran: true, ..Requested::of(&job, to_socket.clone(), ledger.clone()) };
    save.reply(Reply::Done { result: json!({"content": []}), file: Some(SavedFile::uploaded("a.dwg".into(), UPLOAD_ID.into())) });
    assert_eq!(ledger.outcome(&id), Outcome::Applied { edited: Some(false) });
    save.reply(failed());
    assert_eq!(ledger.outcome(&id), Outcome::Refused, "an error that changed nothing");
    let unmeasured = Requested { edited: None, ..save.clone() };
    unmeasured.reply(failed());
    assert_eq!(ledger.outcome(&id), Outcome::Unknown, "before protocol 5 nobody measured it");
    // An open waiting for its download never ran: any reply from the transfer is a refusal.
    let open = Requested::of(&job, to_socket, ledger.clone());
    open.reply(failed());
    assert_eq!(ledger.outcome(&id), Outcome::Refused);
    let replies = std::iter::from_fn(|| frames.try_recv().ok()).filter(|frame| matches!(frame, ToSocket::Reply { .. })).count();
    assert_eq!(replies, 4, "each settled reply also went out");
}

#[test]
fn an_open_by_link_opens_as_the_open_with_data_does_and_shares_its_tab() {
    let dir = folder("runner-open");
    let bytes = dxf_with_circle();
    let (mut runner, mut app) = (Runner::default(), app());
    let ctx = egui::Context::default();
    let (temp, mut file) = TempFile::create(&dir, "part").unwrap();
    file.write_all(&bytes).unwrap();
    drop(file);
    let path = temp.path().to_path_buf();
    let by_link = request("open", json!({"name": "Mặt bằng.dxf", "url": LINK, "size": bytes.len(), "sha256": sha(&bytes)}), false);
    let first = runner.run_with(&mut app, &ctx, PROTOCOL_6, &by_link, Some(temp));
    assert!(texts(&first.reply).contains("\"index\""), "{:?}", first.reply);
    let index = app.session.active;
    assert_eq!(app.session.docs[index].doc.entity_count(), 1);
    assert_eq!(app.session.docs[index].path, None, "the tab has no path, the temp file's least of all");
    assert!(!path.exists(), "the downloaded file is deleted once opened");
    app.session.execute("document.switch", &json!({"index": 0})).unwrap();
    let by_data = request("open", json!({"name": "Mặt bằng.dxf", "data": base64_encode(&bytes)}), false);
    let again = runner.run(&mut app, &ctx, PROTOCOL_6, &by_data);
    assert!(texts(&again.reply).contains("\"alreadyOpen\": true"), "{:?}", again.reply);
    assert_eq!(again.drawing, first.drawing, "the same tab");
    let lost = runner.run(&mut app, &ctx, PROTOCOL_6, &by_link);
    assert_eq!(texts(&lost.reply), NOT_DOWNLOADED, "a link without its download opens nothing");
}

// --- Save by upload -----------------------------------------------------------------------------------------------

const OVER_INLINE: usize = INLINE_SAVE_BYTES as usize + 1;

fn saved_reply(name: &str, bytes: usize) -> Reply {
    Reply::Done {
        result: json!({"content": [{"type": "text", "text": "{}"}]}),
        file: Some(SavedFile::inline(name.into(), base64_encode(&vec![7u8; bytes]))),
    }
}

#[test]
fn routes_follow_size_format_and_inline() {
    let mib = 1u64 << 20;
    assert_eq!(save_route("dwg", 8 * mib, false), Route::Inline, "8 MiB itself goes inline");
    assert_eq!(save_route("dwg", 8 * mib + 1, false), Route::Upload);
    assert_eq!(save_route("docx", 60 * mib, false), Route::Upload);
    assert_eq!(save_route("pdf", 60 * mib, true), Route::TooLargeInline);
    assert_eq!(save_route("pdf", 20 * mib, true), Route::Inline);
    assert_eq!(save_route("png", 20 * mib, false), Route::Inline, "an image always goes inline");
    assert_eq!(save_route("svg", 60 * mib, false), Route::TooLargeImage);
    assert_eq!(save_route("dxf", MAX_UPLOAD_BYTES + 1, false), Route::TooLargeUpload);
    assert_eq!(route_refusal(Route::TooLargeInline, "x").as_deref(), Some(TOO_LARGE_INLINE));
}

#[test]
fn a_save_over_8_mib_goes_by_upload_unless_inline_or_an_image() {
    let save = request("save", json!({"format": "docx"}), false);
    let saved = split_upload(&save, saved_reply("Báo cáo.docx", OVER_INLINE)).unwrap();
    assert_eq!((saved.name.as_str(), decoded_bytes(&saved.data)), ("Báo cáo.docx", OVER_INLINE as u64));
    let inline = request("save", json!({"format": "docx"}), true);
    assert!(matches!(split_upload(&inline, saved_reply("Báo cáo.docx", OVER_INLINE)), Err(Reply::Done { file: Some(f), .. }) if !f.data.is_empty()));
    let png = request("save", json!({"format": "png"}), false);
    assert!(matches!(split_upload(&png, saved_reply("Ảnh.png", OVER_INLINE)), Err(Reply::Done { file: Some(f), .. }) if !f.data.is_empty()));
    assert!(split_upload(&save, saved_reply("Báo cáo.docx", INLINE_SAVE_BYTES as usize)).is_err(), "8 MiB goes inline");
}

fn device() -> Device {
    Device { server: SERVER.into(), token: TOKEN.into(), window: "w-1".into() }
}

fn fast_upload() -> upload::Timing {
    upload::Timing { request: Duration::from_secs(5), retry: vec![Duration::from_millis(5)] }
}

#[test]
fn an_upload_replies_with_its_tus_id_and_no_data() {
    let dir = folder("upload");
    let pi = Pi::serving(Vec::new());
    let bytes: Vec<u8> = (0..OVER_INLINE).map(|i| (i % 251) as u8).collect();
    let saved = SaveUpload { name: "Bản vẽ.dwg".into(), data: base64_encode(&bytes), result: json!({"content": []}) };
    let reply = upload_saved(saved, &device(), "web:1:s1", &dir, pi.as_ref(), &fast_upload(), &Meter::default());
    assert_eq!(reply, Reply::Done { result: json!({"content": []}), file: Some(SavedFile::uploaded("Bản vẽ.dwg".into(), UPLOAD_ID.into())) });
    let s = pi.0.lock().unwrap();
    assert_eq!(s.uploaded, bytes);
    assert_eq!(s.metadata["filename"], "Bản vẽ.dwg");
    assert_eq!(s.metadata["sessionId"], "web:1:s1");
    assert_eq!(s.metadata["window"], "w-1");
    assert!(!s.metadata.contains_key("agentId"));
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new(), "the temp file is deleted after the upload");
}

#[test]
fn a_failed_upload_is_an_error_reply_and_leaves_no_file() {
    let dir = folder("upload-fails");
    let pi = Pi::serving(Vec::new());
    pi.0.lock().unwrap().refuse_upload = Some(500);
    let saved = SaveUpload { name: "Bản vẽ.pdf".into(), data: base64_encode(&vec![1u8; OVER_INLINE]), result: json!({"content": []}) };
    let reply = upload_saved(saved, &device(), "web:1:s1", &dir, pi.as_ref(), &fast_upload(), &Meter::default());
    assert!(is_error(&reply), "an error, never the bytes inline: {reply:?}");
    assert!(texts(&reply).contains("HTTP 500"), "{reply:?}");
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());
}

// --- Through the socket: the replies come later, from other threads -------------------------------------------------

struct Live {
    picore: Picore,
    app: CadApp,
    listener: TcpListener,
    socket: WebSocket<TcpStream>,
    /// `res` frames read while waiting for something else.
    early: Vec<Value>,
    pi: Arc<Pi>,
    dir: PathBuf,
    /// The `progress` frames seen so far.
    progress: Vec<Value>,
}

fn live(tag: &str, pi: Arc<Pi>) -> Live {
    live_with(tag, pi, Duration::from_secs(30), Timing { progress: Duration::from_secs(10), limit: Duration::from_secs(60) })
}

/// `reply`: the socket's own reply timeout; `transfer`: the transfers' progress and limit, also the socket's.
fn live_with(tag: &str, pi: Arc<Pi>, reply: Duration, transfer: Timing) -> Live {
    let dir = folder(tag);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let timing = socket::Timing {
        reply,
        backoff_start: Duration::from_millis(50),
        backoff_max: Duration::from_millis(400),
        idle: Duration::from_secs(60),
        ping: Duration::from_secs(60),
        transfer: transfer.limit,
    };
    let files = Files::with(Some(pi.clone()), dir.clone(), fast_upload(), transfer, Arc::new(|| {}));
    let mut picore = Picore::with_files(egui::Context::default(), window_id(), timing, files);
    picore.connect(&server, TOKEN, "PC");
    let (stream, _) = listener.accept().unwrap();
    let mut socket = tungstenite::accept(stream).unwrap();
    let Message::Text(hello) = socket.read().unwrap() else { panic!("no hello") };
    let hello: Value = serde_json::from_str(hello.as_str()).unwrap();
    assert_eq!((&hello["files"], &hello["receipts"]), (&json!(1), &json!(1)), "{hello}");
    socket.get_mut().set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    Live { picore, app: app(), listener, socket, early: Vec::new(), pi, dir, progress: Vec::new() }
}

impl Live {
    fn send(&mut self, frame: Value) {
        self.socket.send(Message::text(frame.to_string())).unwrap();
    }

    /// Drains frame after frame until the `res` to `id` arrives.
    fn reply_to(&mut self, id: &str) -> Value {
        if let Some(at) = self.early.iter().position(|frame| frame["id"] == id) {
            return self.early.remove(at);
        }
        self.frame_where(|frame| frame["t"] == "res" && frame["id"] == id).unwrap_or_else(|| panic!("no reply to {id}"))
    }

    /// Drains frame after frame until one `wanted` arrives; other `res` frames are kept for [`Live::reply_to`].
    fn frame_where(&mut self, wanted: impl Fn(&Value) -> bool) -> Option<Value> {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            self.picore.drain(&mut self.app, &egui::Context::default());
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                    if wanted(&frame) {
                        return Some(frame);
                    }
                    if frame["t"] == "progress" {
                        self.progress.push(frame);
                    } else if frame["t"] == "res" {
                        self.early.push(frame);
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(error) => panic!("{error}"),
            }
        }
        None
    }

    /// What pi-core hears when it asks after the request `of` (a `receipt`): its outcome.
    fn receipt(&mut self, of: &str) -> String {
        static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let ask = format!("q-{of}-{}", ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.send(json!({"t": "receipt", "id": ask, "of": of}));
        let answer = self.frame_where(|frame| frame["t"] == "receipt_res" && frame["id"] == ask.as_str()).expect("no receipt_res");
        answer["outcome"].as_str().unwrap().to_owned()
    }

    /// pi-core drops the connection; the app connects again, and the new socket is read from here on.
    fn reconnect(&mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
        let (stream, _) = self.listener.accept().unwrap();
        self.socket = tungstenite::accept(stream).unwrap();
        let Message::Text(hello) = self.socket.read().unwrap() else { panic!("no hello") };
        assert!(hello.as_str().contains(r#""t":"hello""#), "{}", hello.as_str());
        self.socket.get_mut().set_read_timeout(Some(Duration::from_millis(10))).unwrap();
    }
}

#[test]
fn an_open_by_link_downloads_off_the_ui_thread_then_opens() {
    let bytes = dxf_with_circle();
    let mut live = live("live-open", Pi::serving(bytes.clone()));
    let tabs = live.app.session.docs.len();
    let args = json!({"name": "Mặt bằng.dxf", "url": LINK, "size": bytes.len(), "sha256": sha(&bytes)});
    live.send(json!({"t": "req", "id": "o1", "session": "s", "tool": "open", "arguments": args}));
    let reply = live.reply_to("o1");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply["result"]["isError"].is_null(), "{reply}");
    assert_eq!(live.app.session.docs.len(), tabs + 1);
    let index = live.app.session.active;
    assert_eq!(reply["drawing"], live.app.session.docs[index].uid.to_string());
    assert_eq!(live.app.session.docs[index].doc.entity_count(), 1);
    let calls = live.pi.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].1.ends_with(LINK) && calls[0].1.starts_with("http://127.0.0.1:"), "joined to the paired server: {}", calls[0].1);
    assert_eq!(left_in(&live.dir), Vec::<PathBuf>::new(), "the downloaded file is gone once opened");
    assert_eq!(live.receipt("o1"), "applied", "the open after its download settles");
    // The open of an older pi-core still works.
    let data = json!({"name": "Khác.dxf", "data": base64_encode(&bytes)});
    live.send(json!({"t": "req", "id": "o2", "session": "s", "tool": "open", "arguments": data}));
    let reply = live.reply_to("o2");
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(live.app.session.docs.len(), tabs + 2);
    live.picore.disconnect();
}

#[test]
fn bad_links_and_oversized_files_are_refused_without_any_http_call() {
    let mut live = live("live-refused", Pi::serving(Vec::new()));
    let tabs = live.app.session.docs.len();
    let cases = [
        ("b1", open_args("https://evil.example/api/files/f-1/signed?sig=x", 10)),
        ("b2", open_args("/api/files/../uploads/x", 10)),
        ("b3", open_args(LINK, MAX_LINK_BYTES + 1)),
    ];
    for (id, args) in cases {
        live.send(json!({"t": "req", "id": id, "session": "s", "tool": "open", "arguments": args}));
        let reply = live.reply_to(id);
        assert_eq!(reply["error"], "bad_request", "{reply}");
        assert_eq!(live.receipt(id), "refused");
    }
    assert!(live.pi.calls().is_empty(), "{:?}", live.pi.calls());
    assert_eq!(live.app.session.docs.len(), tabs);
    live.picore.disconnect();
}

#[test]
fn a_403_link_is_an_error_reply_that_says_so() {
    let pi = Pi::serving(Vec::new());
    pi.0.lock().unwrap().file_answer = Some((403, Vec::new()));
    let mut live = live("live-403", pi);
    live.send(json!({"t": "req", "id": "f1", "session": "s", "tool": "open", "arguments": open_args(LINK, 10)}));
    let reply = live.reply_to("f1");
    assert_eq!((reply["ok"].clone(), reply["result"]["isError"].clone()), (json!(true), json!(true)), "{reply}");
    assert_eq!(reply["result"]["content"][0]["text"], LINK_REFUSED);
    assert_eq!(left_in(&live.dir), Vec::<PathBuf>::new());
    assert_eq!(live.receipt("f1"), "refused", "nothing was opened");
    live.picore.disconnect();
}

/// A `save` of a Word document of more than `bytes` bytes: paragraphs of 30 000 characters, below
/// the 32 767 a run keeps.
fn big_docx(id: &str, bytes: usize, inline: bool) -> Value {
    let paragraphs = vec!["a".repeat(30_000); bytes / 30_000 + 1];
    let args = json!({"format": "docx", "name": "Báo cáo", "title": "Báo cáo", "text": paragraphs});
    json!({"t": "req", "id": id, "session": "web:1:s9", "tool": "save", "arguments": args, "inline": inline})
}

#[test]
fn a_save_over_8_mib_answers_with_its_upload() {
    let mut live = live("live-save", Pi::serving(Vec::new()));
    live.send(big_docx("s1", OVER_INLINE, false));
    let reply = live.reply_to("s1");
    assert_eq!(reply["ok"], true, "{}", reply["result"]);
    assert_eq!(reply["file"], json!({"name": "Báo cáo.docx", "upload": UPLOAD_ID}), "no data beside the upload");
    {
        let s = live.pi.0.lock().unwrap();
        assert!(s.uploaded.len() > OVER_INLINE && s.uploaded.starts_with(b"PK"), "{}", s.uploaded.len());
        assert_eq!(s.metadata["sessionId"], "web:1:s9", "as the request's session");
        assert_eq!(s.metadata["window"].len(), 32, "this window");
    }
    assert_eq!(left_in(&live.dir), Vec::<PathBuf>::new(), "the temp file is deleted after the upload");
    assert_eq!(live.receipt("s1"), "applied", "the upload thread settled it");
    // `inline: true` gets the bytes in the reply, whatever their size.
    live.send(big_docx("s2", OVER_INLINE, true));
    let reply = live.reply_to("s2");
    let file = &reply["file"];
    assert!(file["upload"].is_null(), "{}", reply["result"]);
    assert!(base64_decode(file["data"].as_str().unwrap()).unwrap().len() > OVER_INLINE);
    assert_eq!(live.pi.calls().iter().filter(|(method, ..)| method == "POST").count(), 1, "the inline save uploaded nothing");
    live.picore.disconnect();
}

#[test]
fn a_failed_save_upload_is_an_error_reply() {
    let pi = Pi::serving(Vec::new());
    pi.0.lock().unwrap().refuse_upload = Some(500);
    let mut live = live("live-save-fails", pi);
    live.send(big_docx("s1", OVER_INLINE, false));
    let reply = live.reply_to("s1");
    assert_eq!(reply["result"]["isError"], true, "{}", reply["result"]);
    assert!(reply.get("file").is_none(), "never the bytes inline instead");
    assert_eq!(left_in(&live.dir), Vec::<PathBuf>::new());
    assert_eq!(live.receipt("s1"), "refused", "a save whose file never went changed nothing");
    live.picore.disconnect();
}

// --- Progress frames, the reply timeout and the 15-minute cap (short durations stand in for the real ones) -----------

const FAST: Timing = Timing { progress: Duration::from_millis(40), limit: Duration::from_secs(20) };
/// The socket's own reply timeout, far shorter than the downloads below.
const SHORT_REPLY: Duration = Duration::from_millis(150);
/// The socket's own reply timeout for a save: long enough for the app to write the 8 MiB file before its upload
/// starts, shorter than the upload.
const SAVE_REPLY: Duration = Duration::from_secs(2);

fn slow(file: Vec<u8>, pace: Duration) -> Arc<Pi> {
    let pi = Pi::serving(file);
    pi.0.lock().unwrap().slow = Some(pace);
    pi
}

/// Waits for the transfer thread to end and delete its temp file.
fn emptied(dir: &Path) -> Vec<PathBuf> {
    let until = Instant::now() + Duration::from_secs(10);
    while !left_in(dir).is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    left_in(dir)
}

#[test]
fn a_slow_download_sends_progress_and_outlives_the_reply_timeout() {
    let bytes = dxf_with_circle();
    let mut live = live_with("slow-open", slow(bytes.clone(), Duration::from_millis(200)), SHORT_REPLY, FAST);
    let args = json!({"name": "Mặt bằng.dxf", "url": LINK, "size": bytes.len(), "sha256": sha(&bytes)});
    let asked = Instant::now();
    live.send(json!({"t": "req", "id": "o1", "session": "s", "tool": "open", "arguments": args}));
    let reply = live.reply_to("o1");
    assert!(asked.elapsed() > SHORT_REPLY * 4, "the download took longer than the reply timeout");
    assert_eq!(reply["ok"], true, "no timeout while the file comes down: {reply}");
    assert!(reply["result"]["isError"].is_null(), "{reply}");
    assert_eq!(live.receipt("o1"), "applied");
    let progress = std::mem::take(&mut live.progress);
    assert!(progress.len() >= 5, "{progress:?}");
    assert!(progress.iter().all(|frame| frame["id"] == "o1" && frame["total"] == bytes.len()), "{progress:?}");
    assert_eq!(progress[0]["bytes"], 0, "one at once");
    let counts: Vec<u64> = progress.iter().map(|frame| frame["bytes"].as_u64().unwrap()).collect();
    assert!(counts.windows(2).all(|pair| pair[0] <= pair[1]) && counts.iter().any(|&n| n > 0), "{counts:?}");
    assert_eq!(left_in(&live.dir), Vec::<PathBuf>::new());
    live.picore.disconnect();
}

#[test]
fn a_slow_upload_sends_progress_and_outlives_the_reply_timeout() {
    let mut live = live_with("slow-save", slow(Vec::new(), Duration::from_millis(1500)), SAVE_REPLY, FAST);
    let asked = Instant::now();
    live.send(big_docx("s1", OVER_INLINE, false));
    let reply = live.reply_to("s1");
    assert!(asked.elapsed() > SAVE_REPLY, "the upload took longer than the reply timeout");
    assert_eq!(reply["file"], json!({"name": "Báo cáo.docx", "upload": UPLOAD_ID}), "{reply}");
    let progress = std::mem::take(&mut live.progress);
    assert!(progress.len() >= 5, "{progress:?}");
    let total = progress[0]["total"].as_u64().unwrap();
    assert!(total > OVER_INLINE as u64);
    assert!(progress.iter().any(|frame| frame["bytes"] == upload::PART_BYTES as u64), "the first part counted: {progress:?}");
    assert_eq!(emptied(&live.dir), Vec::<PathBuf>::new());
    live.picore.disconnect();
}

#[test]
fn without_a_transfer_the_reply_timeout_still_fires() {
    let mut live = live_with("no-transfer", Pi::serving(Vec::new()), Duration::from_millis(50), FAST);
    live.send(json!({"t": "req", "id": "t1", "session": "s", "tool": "list_drawings", "arguments": {}}));
    std::thread::sleep(Duration::from_millis(300));
    let reply = live.reply_to("t1");
    assert_eq!(reply["error"], "timeout", "the request waited in the queue past the timeout: {reply}");
    live.picore.disconnect();
}

#[test]
fn a_download_past_the_limit_is_an_error_and_leaves_no_file() {
    let bytes = dxf_with_circle();
    let capped = Timing { progress: Duration::from_millis(40), limit: Duration::from_millis(500) };
    let mut live = live_with("capped-open", slow(bytes.clone(), Duration::from_millis(400)), SHORT_REPLY, capped);
    let tabs = live.app.session.docs.len();
    let args = json!({"name": "Mặt bằng.dxf", "url": LINK, "size": bytes.len(), "sha256": sha(&bytes)});
    live.send(json!({"t": "req", "id": "o1", "session": "s", "tool": "open", "arguments": args}));
    let reply = live.reply_to("o1");
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert_eq!(reply["result"]["content"][0]["text"], TRANSFER_STOPPED);
    assert_eq!(live.receipt("o1"), "refused", "the watch settled it: nothing was opened");
    assert_eq!(emptied(&live.dir), Vec::<PathBuf>::new(), "the partial download is deleted");
    for _ in 0..20 {
        live.picore.drain(&mut live.app, &egui::Context::default());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(live.app.session.docs.len(), tabs, "nothing opens after the error");
    live.picore.disconnect();
}

#[test]
fn an_upload_past_the_limit_is_an_error_and_leaves_no_file() {
    let capped = Timing { progress: Duration::from_millis(40), limit: Duration::from_millis(2500) };
    let mut live = live_with("capped-save", slow(Vec::new(), Duration::from_secs(2)), SAVE_REPLY, capped);
    live.send(big_docx("s1", OVER_INLINE, false));
    let reply = live.reply_to("s1");
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert_eq!(reply["result"]["content"][0]["text"], TRANSFER_STOPPED);
    assert!(reply.get("file").is_none());
    assert_eq!(live.receipt("s1"), "refused", "the watch settled it");
    assert_eq!(emptied(&live.dir), Vec::<PathBuf>::new(), "the temp file is deleted");
    live.picore.disconnect();
}

#[test]
fn progress_settles_nothing_and_a_download_cut_by_a_drop_is_refused() {
    let bytes = dxf_with_circle();
    let mut live = live_with("cut-open", slow(bytes.clone(), Duration::from_millis(300)), Duration::from_secs(30), FAST);
    let tabs = live.app.session.docs.len();
    let args = json!({"name": "Mặt bằng.dxf", "url": LINK, "size": bytes.len(), "sha256": sha(&bytes)});
    live.send(json!({"t": "req", "id": "o1", "session": "s", "tool": "open", "arguments": args}));
    let first = live.frame_where(|frame| frame["t"] == "progress").expect("no progress");
    assert_eq!(first["id"], "o1");
    assert_eq!(live.receipt("o1"), "running", "a transfer under way is still running");
    live.frame_where(|frame| frame["t"] == "progress").expect("no second progress");
    assert_eq!(live.receipt("o1"), "running", "progress frames settle nothing");
    live.reconnect();
    // pi-core gave up on it with the connection: the download stops, the open never runs, and it is refused.
    let until = Instant::now() + Duration::from_secs(20);
    let mut outcome = live.receipt("o1");
    while outcome == "running" && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
        outcome = live.receipt("o1");
    }
    assert_eq!(outcome, "refused");
    assert_eq!(emptied(&live.dir), Vec::<PathBuf>::new(), "the partial download is deleted");
    assert_eq!(live.app.session.docs.len(), tabs, "nothing opened");
    assert!(live.early.iter().all(|frame| frame["id"] != "o1"), "no reply on the new connection: {:?}", live.early);
    live.picore.disconnect();
}

// --- Chat result files over 50 MiB (PIH V06 B3) -------------------------------------------------------------------

#[test]
fn a_result_link_is_a_files_path_on_the_paired_server() {
    let signed = "/api/files/f-1/signed?exp=1&sig=a";
    assert_eq!(result_link(signed, SERVER).as_deref(), Some(format!("{SERVER}{signed}").as_str()), "a path");
    assert_eq!(result_link(signed, "https://pi.example.vn/").as_deref(), Some(format!("{SERVER}{signed}").as_str()));
    assert_eq!(result_link(&format!("{SERVER}{signed}"), SERVER).as_deref(), Some(format!("{SERVER}{signed}").as_str()), "same origin");
    assert_eq!(result_link(&format!("HTTPS://PI.example.vn:443{signed}"), SERVER).as_deref(), Some(format!("{SERVER}{signed}").as_str()));
    for refused in [
        format!("https://evil.example{signed}"),
        format!("http://pi.example.vn{signed}"),
        format!("https://pi.example.vn:8443{signed}"),
        format!("https://pi.example.vn@evil.example{signed}"),
        format!("//evil.example{signed}"),
        "/api/uploads/x".to_owned(),
        format!("{SERVER}/api/sessions/1"),
        "/api/files/../admin".to_owned(),
        "/api/files/%2e%2e/admin".to_owned(),
        "api/files/f-1".to_owned(),
        "javascript:alert(1)".to_owned(),
        String::new(),
    ] {
        assert_eq!(result_link(&refused, SERVER), None, "{refused}");
    }
}

#[test]
fn a_result_download_is_kept_only_when_whole() {
    let dir = folder("result");
    let to = dir.join("bao-cao.pdf");
    let bytes = dxf_with_circle();
    let size = bytes.len() as u64;
    let url = format!("{SERVER}{LINK}");
    let pi = Pi::serving(bytes.clone());
    pi.0.lock().unwrap().file_headers = vec![("content-length", size.to_string()), ("x-content-sha256", sha(&bytes).to_ascii_uppercase())];
    let meter = Meter::default();
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &to, &meter), Ok(sha(&bytes)));
    assert_eq!(std::fs::read(&to).unwrap(), bytes);
    assert_eq!(meter.done(), size);
    assert_eq!(left_in(&dir), vec![to.clone()], "no temp file left");

    // The chat announced another size, the answer another length, or another hash: nothing is kept.
    std::fs::remove_file(&to).unwrap();
    assert_eq!(download_result(&url, TOKEN, size + 1, pi.as_ref(), &to, &Meter::default()), Err(ResultFailure::Mismatch));
    assert_eq!(download_result(&url, TOKEN, size - 1, pi.as_ref(), &to, &Meter::default()), Err(ResultFailure::Mismatch));
    pi.0.lock().unwrap().file_headers = vec![("content-length", (size + 5).to_string())];
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &to, &Meter::default()), Err(ResultFailure::Mismatch));
    pi.0.lock().unwrap().file_headers = vec![("x-content-sha256", "00".repeat(32))];
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &to, &Meter::default()), Err(ResultFailure::Mismatch));
    assert_eq!(left_in(&dir), Vec::<PathBuf>::new());

    // No hash sent (an older pi-core): the sizes alone.
    pi.0.lock().unwrap().file_headers = Vec::new();
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &to, &Meter::default()), Ok(sha(&bytes)));
    pi.0.lock().unwrap().file_answer = Some((403, Vec::new()));
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &dir.join("x.pdf"), &Meter::default()), Err(ResultFailure::Refused));
    let stopped = Meter::default();
    stopped.cancel();
    pi.0.lock().unwrap().file_answer = None;
    assert_eq!(download_result(&url, TOKEN, size, pi.as_ref(), &dir.join("y.pdf"), &stopped), Err(ResultFailure::Stopped));
    assert_eq!(left_in(&dir), vec![to]);
}
