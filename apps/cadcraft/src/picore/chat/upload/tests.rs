use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;

use serde_json::json;

use super::*;

const WAIT: Duration = Duration::from_secs(5);

fn fast_timing() -> Timing {
    Timing { request: Duration::from_secs(1), retry: vec![Duration::from_millis(10), Duration::from_millis(20), Duration::from_millis(40)] }
}

const ID: &str = "0b5f2c3e-8d7a-4c11-9f00-1234567890ab";
const SERVER: &str = "https://pi.example.vn";

/// What the next PATCH meets.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// The network drops the part before pi-core stores it.
    LostBefore,
    /// pi-core stores the part and the answer is lost.
    LostAfter,
}

/// Method, URL and headers of one request.
type Call = (String, String, Vec<(String, String)>);

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    length: u64,
    metadata: HashMap<String, String>,
    data: Vec<u8>,
    exists: bool,
    faults: VecDeque<Fault>,
    /// The POST's answer instead of 201.
    refuse: Option<(u16, String)>,
    location: Option<String>,
    /// The sha256 pi-core claims instead of its own.
    sha256: Option<String>,
}

/// A tus server in memory, as pi-core's `/api/uploads` behaves.
#[derive(Default)]
struct Tus(Mutex<State>);

fn answer(status: u16, headers: &[(&str, String)], body: &str) -> Result<HttpResponse, String> {
    let mut response = HttpResponse::new(status, body.as_bytes().to_vec());
    response.headers = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
    Ok(response)
}

impl HttpClient for Tus {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&[u8]>) -> Result<HttpResponse, String> {
        let mut s = self.0.lock().unwrap();
        s.calls.push((method.to_owned(), url.to_owned(), headers.iter().map(|(n, v)| ((*n).to_owned(), v.clone())).collect()));
        assert!(s.calls.len() < 200, "too many requests");
        let header = |name: &str| headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
        assert_eq!(header("authorization").as_deref(), Some("Bearer tok-1"), "{method} {url}");
        assert!(header("origin").is_none());
        let upload = format!("{SERVER}/api/uploads/{ID}");
        match (method, url) {
            ("POST", u) if u == format!("{SERVER}/api/uploads") => {
                assert_eq!(header("tus-resumable").as_deref(), Some("1.0.0"));
                if let Some((status, body)) = s.refuse.clone() {
                    return answer(status, &[], &body);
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
                s.exists = true;
                let location = s.location.clone().unwrap_or_else(|| format!("/api/uploads/{ID}"));
                answer(201, &[("location", location)], "")
            }
            ("PATCH", u) if u == upload => {
                if !s.exists {
                    return answer(404, &[], "");
                }
                let offset: u64 = header("upload-offset").unwrap().parse().unwrap();
                assert_eq!(header("content-type").as_deref(), Some("application/offset+octet-stream"));
                if offset != s.data.len() as u64 {
                    return answer(409, &[], "");
                }
                let part = body.unwrap();
                match s.faults.pop_front() {
                    Some(Fault::LostBefore) => Err("connection reset".to_owned()),
                    Some(Fault::LostAfter) => {
                        s.data.extend_from_slice(part);
                        Err("connection reset".to_owned())
                    }
                    None => {
                        s.data.extend_from_slice(part);
                        assert!(s.data.len() as u64 <= s.length);
                        answer(204, &[("upload-offset", s.data.len().to_string())], "")
                    }
                }
            }
            ("HEAD", u) if u == upload => {
                if !s.exists {
                    return answer(404, &[], "");
                }
                answer(200, &[("upload-offset", s.data.len().to_string()), ("upload-length", s.length.to_string())], "")
            }
            ("DELETE", u) if u == upload => {
                s.exists = false;
                s.data.clear();
                answer(204, &[], "")
            }
            ("GET", u) if u == format!("{upload}/file") => {
                if s.data.len() as u64 != s.length {
                    return answer(409, &[], r#"{"error":{"code":"upload_incomplete","message":"Tệp chưa tải lên xong."}}"#);
                }
                let sha256 = s.sha256.clone().unwrap_or_else(|| hex(&Sha256::digest(&s.data)));
                let file = json!({"id": "f-9", "name": s.metadata["filename"], "mime": "application/pdf", "size": s.length,
                    "extractStatus": "pending", "sha256": sha256});
                answer(200, &[], &file.to_string())
            }
            _ => answer(404, &[], ""),
        }
    }
}

impl Tus {
    fn with(edit: impl FnOnce(&mut State)) -> Self {
        let tus = Tus::default();
        edit(&mut tus.0.lock().unwrap());
        tus
    }

    fn count(&self, method: &str) -> usize {
        self.0.lock().unwrap().calls.iter().filter(|(m, ..)| m == method).count()
    }
}

/// A file of `size` bytes with a pattern (so a part in the wrong place changes the sha256).
fn file_of(size: usize) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("cadcraft-upload-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Bản vẽ.pdf");
    let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, bytes).unwrap();
    path
}

fn job(path: PathBuf) -> Job {
    Job {
        key: 7,
        server: SERVER.to_owned(),
        token: "tok-1".to_owned(),
        path,
        name: "Bản vẽ.pdf".to_owned(),
        session_id: Some("web:1:s1".to_owned()),
        agent_id: Some("ag-1".to_owned()),
        window: Some("w-1".to_owned()),
        timing: fast_timing(),
    }
}

fn send(tus: &Tus, job: &Job) -> (Result<Value, Failure>, Vec<u64>) {
    let mut seen = Vec::new();
    let outcome = run(job, tus, &AtomicBool::new(false), &mut |sent| seen.push(sent));
    (outcome, seen)
}

const BIG: usize = 2 * PART_BYTES + 5;

#[test]
fn a_file_goes_up_in_parts_from_disk_and_pi_core_has_every_byte() {
    let path = file_of(BIG);
    let tus = Tus::default();
    let (outcome, seen) = send(&tus, &job(path.clone()));
    let file = outcome.unwrap();
    assert_eq!(file["id"], "f-9");
    assert_eq!(seen, [PART_BYTES as u64, 2 * PART_BYTES as u64, BIG as u64]);
    let s = tus.0.lock().unwrap();
    assert_eq!(s.data, std::fs::read(&path).unwrap());
    assert_eq!(s.metadata["filename"], "Bản vẽ.pdf");
    assert_eq!(s.metadata["sessionId"], "web:1:s1");
    assert_eq!(s.metadata["agentId"], "ag-1");
    assert_eq!(s.metadata["window"], "w-1");
}

#[test]
fn a_part_whose_answer_was_lost_is_not_sent_again() {
    let path = file_of(BIG);
    let tus = Tus::with(|s| s.faults.push_back(Fault::LostAfter));
    let (outcome, seen) = send(&tus, &job(path.clone()));
    assert_eq!(outcome.unwrap()["id"], "f-9");
    assert_eq!(tus.count("PATCH"), 3, "the first part went once, its answer was lost; then parts 2 and 3");
    assert_eq!(tus.count("HEAD"), 1);
    assert_eq!(seen.last(), Some(&(BIG as u64)));
    assert_eq!(tus.0.lock().unwrap().data, std::fs::read(&path).unwrap());
}

#[test]
fn a_part_lost_on_the_way_is_sent_again() {
    let path = file_of(BIG);
    let tus = Tus::with(|s| s.faults.extend([Fault::LostBefore, Fault::LostBefore]));
    let (outcome, _) = send(&tus, &job(path.clone()));
    assert_eq!(outcome.unwrap()["id"], "f-9");
    assert_eq!(tus.count("PATCH"), 5);
    assert_eq!(tus.0.lock().unwrap().data, std::fs::read(&path).unwrap());
}

#[test]
fn a_network_that_never_comes_back_gives_up_after_a_bounded_wait() {
    let path = file_of(10);
    let tus = Tus::with(|s| s.faults.extend([Fault::LostBefore; 20]));
    let (outcome, seen) = send(&tus, &job(path));
    assert_eq!(outcome, Err(Failure::Failed(UPLOAD_LOST.into())));
    assert_eq!(tus.count("PATCH"), MAX_STALLS as usize + 1);
    assert!(seen.is_empty());
}

#[test]
fn a_pi_core_without_device_uploads_is_told_apart() {
    for status in [401, 404] {
        let tus = Tus::with(|s| s.refuse = Some((status, r#"{"error":{"code":"unauthorized","message":"Login required"}}"#.into())));
        let (outcome, _) = send(&tus, &job(file_of(10)));
        assert_eq!(outcome, Err(Failure::NotHere), "HTTP {status}");
        assert_eq!(tus.count("PATCH"), 0);
    }
}

#[test]
fn a_file_over_the_limit_says_pi_cores_words_before_any_byte() {
    let body = r#"{"error":{"code":"payload_too_large","message":"Tệp vượt quá 200 MB."},"trace_id":"t"}"#;
    let tus = Tus::with(|s| s.refuse = Some((413, body.into())));
    let (outcome, _) = send(&tus, &job(file_of(10)));
    assert_eq!(outcome, Err(Failure::Failed("Tệp vượt quá 200 MB.".into())));
    assert_eq!(tus.count("PATCH"), 0);
}

#[test]
fn pi_cores_english_refusals_are_not_shown_as_they_are() {
    let tus = Tus::with(|s| s.refuse = Some((400, r#"{"error":{"code":"length_required","message":"Upload-Length is required"}}"#.into())));
    let (outcome, _) = send(&tus, &job(file_of(10)));
    assert_eq!(outcome, Err(Failure::Failed("pi-core không nhận tệp (HTTP 400).".into())));
}

#[test]
fn a_file_pi_core_holds_differently_fails() {
    let tus = Tus::with(|s| s.sha256 = Some("00".repeat(32)));
    let (outcome, _) = send(&tus, &job(file_of(100)));
    assert_eq!(outcome, Err(Failure::Failed(UPLOAD_MISMATCH.into())));
}

#[test]
fn removing_the_file_stops_the_upload_and_drops_it_on_pi_core() {
    let tus = Tus::default();
    let cancel = AtomicBool::new(false);
    let outcome = run(&job(file_of(BIG)), &tus, &cancel, &mut |_| cancel.store(true, Ordering::SeqCst));
    assert_eq!(outcome, Err(Failure::Cancelled));
    assert_eq!(tus.count("PATCH"), 1);
    assert_eq!(tus.count("DELETE"), 1);
    assert!(!tus.0.lock().unwrap().exists);
}

#[test]
fn the_token_never_goes_to_a_host_pi_core_names() {
    let tus = Tus::with(|s| s.location = Some(format!("https://elsewhere.example/api/uploads/{ID}?x=1")));
    let (outcome, _) = send(&tus, &job(file_of(10)));
    assert_eq!(outcome.unwrap()["id"], "f-9");
    let s = tus.0.lock().unwrap();
    assert!(s.calls.iter().all(|(_, url, _)| url.starts_with(SERVER)), "{:?}", s.calls);
}

#[test]
fn an_empty_or_missing_file_is_not_sent() {
    let tus = Tus::default();
    let (outcome, _) = send(&tus, &job(file_of(0)));
    assert_eq!(outcome, Err(Failure::Failed(UPLOAD_EMPTY.into())));
    let mut gone = job(PathBuf::from("Z:/khong-co/tep.pdf"));
    gone.name = "tep.pdf".into();
    let (outcome, _) = send(&tus, &gone);
    assert!(matches!(outcome, Err(Failure::Failed(why)) if why.starts_with("Không đọc được tep.pdf")));
    assert_eq!(tus.count("POST"), 0);
}

#[test]
fn the_thread_reports_progress_then_the_file() {
    let tus: Arc<dyn HttpClient> = Arc::new(Tus::default());
    let (to_app, from_upload) = std::sync::mpsc::channel();
    start(job(file_of(PART_BYTES + 1)), tus, to_app, Arc::new(AtomicBool::new(false)), Arc::new(|| {})).unwrap();
    let mut got = Vec::new();
    while let Ok(message) = from_upload.recv_timeout(WAIT) {
        let done = matches!(message, UploadMsg::Done { .. });
        got.push(message);
        if done {
            break;
        }
    }
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0], UploadMsg::Progress { key: 7, sent: PART_BYTES as u64 });
    assert!(matches!(&got[2], UploadMsg::Done { key: 7, outcome: Ok(file) } if file["id"] == "f-9"));
}
