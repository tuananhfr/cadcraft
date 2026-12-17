//! The desktop's [`AssistantHost`]: chat with the user's pi-core assistant over a second WebSocket
//! (`/ws`, pi-core's own chat protocol) with the device token, never over the device socket, so a
//! long chat frame cannot hold up a drawing request.
//!
//! The socket lives on its own thread ([`client`]); its frames build the chat state on the UI
//! thread ([`store`]) in [`DesktopAssistant::update`], which the app calls every frame.

mod client;
mod errors;
mod frames;
mod results;
mod review_log;
mod store;
pub mod upload;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::assistant::{
    AgentChoice, ApprovalDecision, AssistantHost, ChatLink, ChatSummary, Conversation, FileFetch, FormState, ProjectChoice, SearchHit, TabChat,
    Upload,
};

use super::drawing_ref::path_hash;
use super::files::{Meter, ResultFailure};
use client::{FromClient, ToClient};
use store::{Store, TabRef};
use upload::{Failure as UploadFailure, HttpClient, UploadMsg};

/// How long the download of a chat result file over 50 MiB may take.
const LARGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// The end of a chat result file's download: its id, and the checked file with its MIME type, or why not.
type LargeDone = (String, Result<(PathBuf, String, String), ResultFailure>);

/// A file going up through tus on a thread of its own.
struct Sending {
    cancel: Arc<AtomicBool>,
    path: PathBuf,
}

struct Link {
    to_client: Sender<ToClient>,
    from_client: Receiver<FromClient>,
    /// The thread stopped by itself (revoked or refused); connecting again starts a new one.
    ended: bool,
}

struct Inner {
    store: Store,
    link: Option<Link>,
    /// The server and device token in use.
    credentials: Option<(String, String)>,
    /// Open tabs: id (`DocState::uid`) -> title.
    titles: HashMap<String, String>,
    take_over: bool,
    /// This process's window, named on uploads so pi-core picks the panel's agent by its protocol.
    window: Option<String>,
    /// Upload threads by the store's key.
    sending: HashMap<u64, Sending>,
    upload_tx: Sender<UploadMsg>,
    upload_rx: Receiver<UploadMsg>,
    wake: upload::Wake,
    /// Tests answer the uploads; `None` is the network.
    http: Option<Arc<dyn HttpClient>>,
    upload_timing: upload::Timing,
    /// Chat result files over 50 MiB coming down, by file id.
    large: HashMap<String, Arc<Meter>>,
    large_tx: Sender<LargeDone>,
    large_rx: Receiver<LargeDone>,
    /// Where result files go ([`results::root`]).
    results_root: PathBuf,
    /// The "Tôi đã kiểm" log ([`review_log`]); `None` without a config folder.
    review_log: Option<PathBuf>,
    /// The log's marks (file id → SHA-256), read on first need.
    reviewed: Option<HashMap<String, String>>,
}

pub struct DesktopAssistant {
    ctx: egui::Context,
    timing: client::Timing,
    inner: RefCell<Inner>,
}

impl DesktopAssistant {
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_timing(ctx, client::Timing::default())
    }

    fn with_timing(ctx: egui::Context, timing: client::Timing) -> Self {
        Self::with_uploads(ctx, timing, None, upload::Timing::default())
    }

    fn with_uploads(ctx: egui::Context, timing: client::Timing, http: Option<Arc<dyn HttpClient>>, upload_timing: upload::Timing) -> Self {
        let (upload_tx, upload_rx) = std::sync::mpsc::channel();
        let (large_tx, large_rx) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        let inner = Inner {
            store: Store::new(false),
            link: None,
            credentials: None,
            titles: HashMap::new(),
            take_over: false,
            window: None,
            sending: HashMap::new(),
            upload_tx,
            upload_rx,
            wake: Arc::new(move || repaint.request_repaint()),
            http,
            upload_timing,
            large: HashMap::new(),
            large_tx,
            large_rx,
            results_root: results::root(),
            // Tests never touch the user's log.
            review_log: if cfg!(test) { None } else { crate::config_dir().map(|dir| review_log::path_in(&dir)) },
            reviewed: None,
        };
        DesktopAssistant { ctx, timing, inner: RefCell::new(inner) }
    }

    /// A new store: the uploads in flight of the old one stop.
    fn reset_store(inner: &mut Inner, paired: bool) {
        for (_, sending) in inner.sending.drain() {
            sending.cancel.store(true, Ordering::SeqCst);
        }
        for (_, meter) in inner.large.drain() {
            meter.cancel();
        }
        inner.store = Store::new(paired);
    }

    /// Connects with the device socket's server and token as this process's `window`; the same
    /// pair again keeps a live connection.
    pub fn connect(&self, server: &str, token: &str, window: &str) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let credentials = (server.to_owned(), token.to_owned());
        let live = inner.link.as_ref().is_some_and(|link| !link.ended);
        if live && inner.credentials.as_ref() == Some(&credentials) {
            return;
        }
        Self::close_link(&mut inner);
        inner.window = Some(window.to_owned());
        // Another token may be another account: nothing of the last one stays.
        if inner.credentials.as_ref() != Some(&credentials) {
            Self::reset_store(&mut inner, true);
        }
        let url = match client::chat_url(server, window) {
            Ok(url) => url,
            Err(message) => {
                log::warn!("pi-core chat: {message}");
                inner.credentials = None;
                Self::reset_store(&mut inner, false);
                return;
            }
        };
        let (to_client, client_rx) = std::sync::mpsc::channel();
        let (client_tx, from_client) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let config = client::Config { url, token: token.to_owned(), timing: self.timing };
        if let Err(error) = client::start(config, client_tx, client_rx, Arc::new(move || ctx.request_repaint())) {
            log::error!("pi-core chat: the connection thread did not start: {error}");
            inner.store.lost();
        }
        inner.credentials = Some(credentials);
        inner.link = Some(Link { to_client, from_client, ended: false });
    }

    /// Closes the connection and forgets everything loaded: the panel goes back to not paired.
    pub fn disconnect(&self) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        Self::close_link(&mut inner);
        inner.credentials = None;
        Self::reset_store(&mut inner, false);
    }

    fn close_link(inner: &mut Inner) {
        if let Some(link) = inner.link.take() {
            let _ = link.to_client.send(ToClient::Stop);
        }
    }

    /// Each frame, on the UI thread: notes the open tabs (a closed tab's conversation goes) and
    /// whether another window holds the drawing socket, applies what the socket received, then
    /// shows the chat of the tab in view. True once after [`AssistantHost::take_over`].
    pub fn update(&self, app: &mut CadApp, device_replaced: bool) -> bool {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return false };
        let docs = &app.session.docs;
        let same = docs.len() == inner.titles.len() && docs.iter().all(|doc| inner.titles.get(&doc.uid.to_string()) == Some(&doc.title));
        if !same {
            let open: HashMap<String, String> = docs.iter().map(|doc| (doc.uid.to_string(), doc.title.clone())).collect();
            let closed: Vec<u64> = inner.titles.keys().filter(|id| !open.contains_key(*id)).filter_map(|id| id.parse().ok()).collect();
            for uid in closed {
                inner.store.close_tab(uid);
            }
            inner.titles = open;
        }
        inner.store.set_replaced(device_replaced);
        drop(inner);
        self.poll();
        self.follow_drawing(app);
        self.inner.try_borrow_mut().is_ok_and(|mut inner| std::mem::take(&mut inner.take_over))
    }

    /// The tab in view picks the conversation the panel shows. A file saved before it had a key
    /// is matched by its path and takes its chat's key while the tab is untouched.
    fn follow_drawing(&self, app: &mut CadApp) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let inner = &mut *inner;
        let seen = app.session.state().ok().and_then(|st| {
            let key = st.drawing().agent.key.clone()?;
            // A saved key names the drawing itself; the path only stands in until then.
            let path_hash = if st.agent_key_saved { None } else { st.path.as_deref().map(path_hash) };
            Some(TabRef { uid: st.uid, key, path_hash, title: st.title.clone() })
        });
        inner.store.set_view(seen);
        if let Some((uid, key)) = inner.store.take_adoption() {
            // A touched tab keeps its own key; its chat stays matched by the path.
            app.session.adopt_agent_key(uid, &key);
        }
        Self::flush(inner);
    }

    /// Applies what the socket thread sent, then sends what the store asked for.
    fn poll(&self) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let inner = &mut *inner;
        Self::poll_uploads(inner);
        Self::poll_large(inner);
        let Some(link) = &mut inner.link else {
            Self::flush(inner);
            return;
        };
        let mut revoked = false;
        while let Ok(message) = link.from_client.try_recv() {
            match message {
                FromClient::Online => inner.store.connected(),
                FromClient::Lost => inner.store.lost(),
                FromClient::Revoked => {
                    link.ended = true;
                    revoked = true;
                }
                FromClient::Unsupported => {
                    link.ended = true;
                    inner.store.set_unsupported();
                }
                FromClient::Frame(frame) => inner.store.on_frame(frame),
            }
        }
        if revoked {
            inner.link = None;
            inner.credentials = None;
            Self::reset_store(inner, false);
            return;
        }
        Self::flush(inner);
    }

    fn flush(inner: &mut Inner) {
        Self::start_uploads(inner);
        Self::start_large(inner);
        let frames = inner.store.take_outbox();
        if let Some(link) = &inner.link {
            for frame in frames {
                let _ = link.to_client.send(ToClient::Send(frame));
            }
        }
    }

    /// A thread for each file the store has for sending, with the chat's server and device token.
    fn start_uploads(inner: &mut Inner) {
        for transfer in inner.store.take_transfers() {
            let Some((server, token)) = inner.credentials.clone() else {
                inner.store.upload_finished(transfer.key, Err(store::OFFLINE.to_owned()));
                continue;
            };
            let http = inner.http.clone().unwrap_or_else(|| {
                Arc::new(upload::UreqHttp::new(server.starts_with("https://"), inner.upload_timing.request)) as Arc<dyn HttpClient>
            });
            let job = upload::Job {
                key: transfer.key,
                server,
                token,
                path: transfer.path.clone(),
                name: transfer.name,
                session_id: transfer.session_id,
                agent_id: transfer.agent_id,
                window: inner.window.clone(),
                timing: inner.upload_timing.clone(),
            };
            let cancel = Arc::new(AtomicBool::new(false));
            match upload::start(job, http, inner.upload_tx.clone(), cancel.clone(), inner.wake.clone()) {
                Ok(()) => {
                    inner.sending.insert(transfer.key, Sending { cancel, path: transfer.path });
                }
                Err(error) => {
                    log::error!("pi-core chat: the upload thread did not start: {error}");
                    inner.store.upload_finished(transfer.key, Err("Tệp này không đọc được.".to_owned()));
                }
            }
        }
    }

    /// A thread for each chat result file over 50 MiB the store has for downloading, by its link when the link is on
    /// the paired server, into the result folder.
    fn start_large(inner: &mut Inner) {
        for large in inner.store.take_large() {
            let Some((server, token)) = inner.credentials.clone() else {
                inner.store.large_finished(&large.id, Err(store::OFFLINE.to_owned()));
                continue;
            };
            let Some(url) = super::files::result_link(&large.url, &server) else {
                log::warn!("pi-core chat: a file link off the paired server was refused");
                inner.store.large_finished(&large.id, Err(LINK_NOT_HERE.to_owned()));
                continue;
            };
            let Some(to) = results::path_of(&inner.results_root, &large.id, &large.name) else {
                inner.store.large_finished(&large.id, Err(BAD_ID.to_owned()));
                continue;
            };
            let http = inner
                .http
                .clone()
                .unwrap_or_else(|| Arc::new(upload::UreqHttp::new(server.starts_with("https://"), LARGE_TIMEOUT)) as Arc<dyn HttpClient>);
            let meter = Arc::new(Meter::default());
            let (id, size, mime) = (large.id.clone(), large.size, large.mime);
            let (done, wake, heard) = (inner.large_tx.clone(), inner.wake.clone(), meter.clone());
            let worker = std::thread::Builder::new().name("picore-result-download".into()).spawn(move || {
                let outcome = match to.parent().map(std::fs::create_dir_all) {
                    Some(Err(error)) => Err(ResultFailure::Failed(error.to_string())),
                    _ => super::files::download_result(&url, &token, size, http.as_ref(), &to, &heard).map(|sha256| (to, mime, sha256)),
                };
                let _ = done.send((id, outcome));
                wake();
            });
            match worker {
                Ok(_) => {
                    inner.large.insert(large.id, meter);
                }
                Err(error) => {
                    log::error!("pi-core chat: the download thread did not start: {error}");
                    inner.store.large_finished(&large.id, Err(NOT_DOWNLOADED.to_owned()));
                }
            }
        }
    }

    fn poll_large(inner: &mut Inner) {
        while let Ok((id, outcome)) = inner.large_rx.try_recv() {
            // A download stopped with its store ends with nothing to show.
            if inner.large.remove(&id).is_none() {
                continue;
            }
            let outcome = outcome.map_err(|failure| match failure {
                ResultFailure::Mismatch => cadcraft_ui_egui::assistant::corrupt_file_text(),
                ResultFailure::Refused => LINK_REFUSED.to_owned(),
                ResultFailure::Stopped => NOT_DOWNLOADED.to_owned(),
                ResultFailure::Failed(why) => format!("{NOT_DOWNLOADED} ({why})"),
            });
            inner.store.large_finished(&id, outcome);
        }
    }

    fn poll_uploads(inner: &mut Inner) {
        while let Ok(message) = inner.upload_rx.try_recv() {
            match message {
                UploadMsg::Progress { key, sent } => {
                    if inner.sending.contains_key(&key) {
                        inner.store.upload_sent(key, sent);
                    }
                }
                UploadMsg::Done { key, outcome } => {
                    // A removed file's thread ends with nothing to show.
                    let Some(sending) = inner.sending.remove(&key) else { continue };
                    match outcome {
                        Ok(file) => inner.store.upload_finished(key, Ok(file)),
                        Err(UploadFailure::NotHere) => Self::upload_on_socket(inner, key, &sending.path),
                        Err(UploadFailure::Cancelled) => {}
                        Err(UploadFailure::Failed(why)) => inner.store.upload_finished(key, Err(why)),
                    }
                }
            }
        }
    }

    /// pi-core takes no device uploads: a file that fits goes as `files.upload` on the chat socket, as before.
    fn upload_on_socket(inner: &mut Inner, key: u64, path: &Path) {
        let fits = std::fs::metadata(path).is_ok_and(|meta| meta.len() <= store::UPLOAD_MAX_BYTES as u64);
        if !fits {
            inner.store.upload_finished(key, Err(store::UPLOAD_OLD_PICORE.to_owned()));
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => inner.store.upload_inline(key, &bytes),
            Err(error) => inner.store.upload_finished(key, Err(format!("Không đọc được tệp: {error}"))),
        }
    }

    /// Runs `f` on the store, then sends what it asked for.
    fn with_store<T>(&self, fallback: T, f: impl FnOnce(&mut Store) -> T) -> T {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return fallback };
        let value = f(&mut inner.store);
        Self::flush(&mut inner);
        value
    }
}

const LINK_NOT_HERE: &str = "pi-core gửi liên kết tải tệp không thuộc máy chủ đã liên kết; không tải.";
const BAD_ID: &str = "Mã tệp từ pi-core không hợp lệ.";
const LINK_REFUSED: &str = "pi-core từ chối liên kết tải tệp (không hợp lệ hoặc đã hết hạn). Thử lại.";
const NOT_DOWNLOADED: &str = "Không tải được tệp từ pi-core.";
const NO_REVIEW_LOG: &str = "Máy này không có thư mục cấu hình UbotCAD để ghi nhật ký kiểm.";
const NOT_CHECKED_YET: &str = "Mở ngay hoặc tải tệp về để kiểm trước.";

/// A random (version 4) UUID for `agent.run`'s idempotency key.
fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // The key only has to be unique to this user's runs.
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        bytes = nanos.to_le_bytes();
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

impl AssistantHost for DesktopAssistant {
    fn state(&self) -> ChatLink {
        // Only while this thread is inside `update`, which draws nothing.
        self.inner.try_borrow().map(|inner| inner.store.link()).unwrap_or(ChatLink::Connecting)
    }

    fn chats(&self) -> Vec<ChatSummary> {
        self.inner.try_borrow().map(|inner| inner.store.chats()).unwrap_or_default()
    }

    fn reload_chats(&self) {
        self.with_store((), Store::reload_chats);
    }

    fn tab_chats(&self) -> Vec<(u64, TabChat)> {
        self.inner.try_borrow().map(|inner| inner.store.tab_chats()).unwrap_or_default()
    }

    fn current(&self) -> Option<Conversation> {
        self.inner.try_borrow().ok().and_then(|inner| inner.store.current(&inner.titles))
    }

    fn open_chat(&self, id: Option<&str>) {
        self.with_store((), |store| store.open_chat(id));
    }

    fn send(&self, text: &str, pointing: Option<serde_json::Value>, files: &[String]) {
        self.with_store((), |store| store.send(text, uuid_v4(), pointing, files));
    }

    fn upload(&self, name: &str, bytes: Arc<[u8]>) -> u64 {
        // Key 0 is never handed out, so a call made while the store is busy reads as no upload.
        self.with_store(0, |store| store.upload(name, &bytes))
    }

    fn upload_file(&self, path: &Path) -> u64 {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        // Key 0 is never handed out, so a call made while the store is busy reads as no upload.
        self.with_store(0, |store| match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => store.upload_file(&name, path.to_path_buf(), meta.len()),
            Ok(_) => store.upload_refused(&name, &format!("{name} không phải là tệp.")),
            Err(error) => store.upload_refused(&name, &format!("Không đọc được {name}: {error}")),
        })
    }

    fn upload_state(&self, key: u64) -> Option<Upload> {
        self.inner.try_borrow().ok().and_then(|inner| inner.store.upload_state(key))
    }

    fn forget_upload(&self, key: u64) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        if let Some(sending) = inner.sending.remove(&key) {
            sending.cancel.store(true, Ordering::SeqCst);
        }
        inner.store.forget_upload(key);
    }

    fn stop(&self) {
        self.with_store((), Store::stop);
    }

    fn task_cards(&self) -> (Vec<serde_json::Value>, bool) {
        self.inner.try_borrow().map(|inner| inner.store.task_cards()).unwrap_or_default()
    }

    fn task_action(&self, payload: serde_json::Value) {
        self.with_store((), |store| store.task_action(payload));
    }

    fn task_catalog(&self) -> (Option<Vec<serde_json::Value>>, bool, Option<String>) {
        self.inner.try_borrow().map(|inner| inner.store.task_catalog()).unwrap_or_default()
    }

    fn load_task_catalog(&self) {
        self.with_store((), Store::load_task_catalog);
    }

    fn create_task(&self, catalog_id: &str, request: &str, values: serde_json::Value) {
        self.with_store((), |store| store.create_task(catalog_id, request, values));
    }

    fn create_task_with_files(&self, catalog_id: &str, request: &str, values: serde_json::Value, files: Vec<serde_json::Value>) {
        self.with_store((), |store| store.create_task_with_files(catalog_id, request, values, files));
    }

    fn approve(&self, approval_id: &str, decision: ApprovalDecision) {
        self.with_store((), |store| store.approve(approval_id, decision));
    }

    fn agents(&self) -> AgentChoice {
        self.inner.try_borrow().map(|inner| inner.store.agents()).unwrap_or_default()
    }

    fn reload_agents(&self) {
        self.with_store((), |store| store.reload_agents(std::time::Instant::now()));
    }

    fn select_agent(&self, id: &str) {
        self.with_store((), |store| store.select_agent(id));
    }

    fn projects(&self) -> ProjectChoice {
        self.inner.try_borrow().map(|inner| inner.store.projects()).unwrap_or_default()
    }

    fn select_project(&self, id: Option<&str>) {
        self.with_store((), |store| store.select_project(id));
    }

    fn save_version(&self) {
        self.with_store((), Store::save_version);
    }

    fn can_save_version(&self) -> bool {
        self.inner.try_borrow().is_ok_and(|inner| inner.store.can_save_version())
    }

    fn file(&self, file_id: &str) -> FileFetch {
        match self.with_store(FileFetch::Pending, |store| store.file(file_id)) {
            FileFetch::Downloading { total, .. } => {
                let done = self.inner.try_borrow().ok().and_then(|inner| inner.large.get(file_id).map(|meter| meter.done())).unwrap_or(0);
                FileFetch::Downloading { done, total }
            }
            fetch => fetch,
        }
    }

    fn retry_file(&self, file_id: &str) {
        self.with_store((), |store| store.retry_file(file_id));
    }

    fn local_copy(&self, file_id: &str, name: &str) -> Result<PathBuf, String> {
        let root = self.inner.try_borrow().map(|inner| inner.results_root.clone()).map_err(|_| NOT_DOWNLOADED.to_owned())?;
        self.with_store(Err(NOT_DOWNLOADED.to_owned()), |store| {
            if let Some(path) = store.checked_on_disk(file_id) {
                return Ok(path);
            }
            match store.file(file_id) {
                FileFetch::Ready(bytes, _) => results::local_copy(&root, file_id, name, &bytes),
                FileFetch::Failed(why) => Err(why),
                FileFetch::Pending | FileFetch::Downloading { .. } | FileFetch::OnDisk(..) => Err(NOT_DOWNLOADED.to_owned()),
            }
        })
    }

    fn keeps_review_log(&self) -> bool {
        self.inner.try_borrow().is_ok_and(|inner| inner.review_log.is_some())
    }

    fn checked(&self, file_id: &str) -> bool {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return false };
        let Some(path) = inner.review_log.clone() else { return false };
        inner.reviewed.get_or_insert_with(|| review_log::read(&path)).contains_key(file_id)
    }

    fn mark_checked(&self, file_id: &str, name: &str) -> Result<(), String> {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return Err(NOT_CHECKED_YET.to_owned()) };
        let path = inner.review_log.clone().ok_or_else(|| NO_REVIEW_LOG.to_owned())?;
        let (size, sha256) = inner.store.checked_bytes(file_id).ok_or_else(|| NOT_CHECKED_YET.to_owned())?;
        review_log::append(&path, &review_log::Mark { id: file_id.to_owned(), name: name.to_owned(), size, sha256: sha256.clone() })?;
        inner.reviewed.get_or_insert_with(|| review_log::read(&path)).insert(file_id.to_owned(), sha256);
        Ok(())
    }

    fn take_over(&self) {
        if let Ok(mut inner) = self.inner.try_borrow_mut() {
            inner.take_over = true;
        }
        self.ctx.request_repaint();
    }

    fn submit_form(&self, instance_id: &str, values: serde_json::Value) {
        self.with_store((), |store| store.submit_form(instance_id, values));
    }

    fn form_state(&self, instance_id: &str) -> FormState {
        self.inner.try_borrow().map(|inner| inner.store.form_state(instance_id)).unwrap_or_default()
    }

    fn rename_chat(&self, id: &str, title: &str) {
        self.with_store((), |store| store.rename_chat(id, title));
    }

    fn delete_chat(&self, id: &str) {
        self.with_store((), |store| store.delete_chat(id));
    }

    fn search(&self, query: &str) {
        self.with_store((), |store| store.search(query));
    }

    fn search_results(&self) -> Option<Vec<SearchHit>> {
        self.inner.try_borrow().ok().and_then(|inner| inner.store.search_results())
    }

    fn set_auto_check(&self, on: bool) {
        self.with_store((), |store| store.set_auto_check(on));
    }

    fn run_check(&self) {
        self.with_store((), Store::run_check);
    }

    fn fix_failed(&self) {
        self.with_store((), |store| store.fix_failed(uuid_v4()));
    }
}

#[cfg(test)]
mod tests;
