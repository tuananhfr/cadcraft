//! The desktop's [`AssistantHost`]: chat with the user's pi-core assistant over a second WebSocket
//! (`/ws`, pi-core's own chat protocol) with the device token, never over the device socket, so a
//! long chat frame cannot hold up a drawing request.
//!
//! The socket lives on its own thread ([`client`]); its frames build the chat state on the UI
//! thread ([`store`]) in [`DesktopAssistant::update`], which the app calls every frame.

mod client;
mod errors;
mod frames;
mod store;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::assistant::{
    AgentChoice, ApprovalDecision, AssistantHost, ChatLink, ChatSummary, Conversation, FileFetch, FormState, ProjectChoice, SearchHit, Upload,
};

use super::drawing_ref::path_hash;
use client::{FromClient, ToClient};
use store::Store;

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
        let inner = Inner { store: Store::new(false), link: None, credentials: None, titles: HashMap::new(), take_over: false };
        DesktopAssistant { ctx, timing, inner: RefCell::new(inner) }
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
        // Another token may be another account: nothing of the last one stays.
        if inner.credentials.as_ref() != Some(&credentials) {
            inner.store = Store::new(true);
        }
        let url = match client::chat_url(server, window) {
            Ok(url) => url,
            Err(message) => {
                log::warn!("pi-core chat: {message}");
                inner.credentials = None;
                inner.store = Store::new(false);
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
        inner.store = Store::new(false);
    }

    fn close_link(inner: &mut Inner) {
        if let Some(link) = inner.link.take() {
            let _ = link.to_client.send(ToClient::Stop);
        }
    }

    /// Each frame, on the UI thread: notes the open tabs and whether another window holds the
    /// drawing socket, applies what the socket received, then follows the drawing in view to its
    /// chat. True once after [`AssistantHost::take_over`].
    pub fn update(&self, app: &mut CadApp, device_replaced: bool) -> bool {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return false };
        let docs = &app.session.docs;
        let same = docs.len() == inner.titles.len() && docs.iter().all(|doc| inner.titles.get(&doc.uid.to_string()) == Some(&doc.title));
        if !same {
            inner.titles = docs.iter().map(|doc| (doc.uid.to_string(), doc.title.clone())).collect();
        }
        inner.store.set_replaced(device_replaced);
        drop(inner);
        self.poll();
        self.follow_drawing(app);
        self.inner.try_borrow_mut().is_ok_and(|mut inner| std::mem::take(&mut inner.take_over))
    }

    /// Once per drawing that comes into view: its newest chat opens when the panel is idle and its
    /// input empty, else the panel offers it. A file saved before it had a key is matched by its
    /// path and takes its chat's key while the tab is untouched.
    fn follow_drawing(&self, app: &mut CadApp) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let inner = &mut *inner;
        let seen = app.session.state().ok().and_then(|st| {
            let key = st.drawing().agent.key.clone()?;
            // A saved key names the drawing itself; the path only stands in until then.
            let path_hash = if st.agent_key_saved { None } else { st.path.as_deref().map(path_hash) };
            Some((st.uid, key, path_hash))
        });
        inner.store.set_drawing(seen.as_ref().map(|(_, key, path_hash)| (key.clone(), path_hash.clone())));
        let Some((uid, key, path_hash)) = seen else { return };
        if !inner.store.take_undecided() {
            return;
        }
        let Some((id, adopt)) = inner.store.chat_for_drawing(&key, path_hash.as_deref()) else {
            // The loaded list holds one project's chats; pi-core looks in all of them.
            if inner.store.idle() && cadcraft_ui_egui::assistant::panel::input_empty(app) {
                inner.store.ask_drawing_chat();
                Self::flush(inner);
            }
            return;
        };
        if let Some(adopt) = adopt
            && app.session.adopt_agent_key(uid, &adopt)
        {
            inner.store.adopted(adopt);
        }
        if inner.store.idle() && cadcraft_ui_egui::assistant::panel::input_empty(app) {
            if inner.store.open_id() != Some(id.as_str()) {
                inner.store.open_chat(Some(&id));
            }
        } else {
            inner.store.offer_drawing_chat(id);
        }
        Self::flush(inner);
    }

    /// Applies what the socket thread sent, then sends what the store asked for.
    fn poll(&self) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let inner = &mut *inner;
        let Some(link) = &mut inner.link else { return };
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
            inner.store = Store::new(false);
            return;
        }
        Self::flush(inner);
    }

    fn flush(inner: &mut Inner) {
        let frames = inner.store.take_outbox();
        if let Some(link) = &inner.link {
            for frame in frames {
                let _ = link.to_client.send(ToClient::Send(frame));
            }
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

    fn drawing_chat(&self) -> Option<ChatSummary> {
        self.inner.try_borrow().ok().and_then(|inner| inner.store.drawing_chat())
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

    fn upload_state(&self, key: u64) -> Option<Upload> {
        self.inner.try_borrow().ok().and_then(|inner| inner.store.upload_state(key))
    }

    fn forget_upload(&self, key: u64) {
        self.with_store((), |store| store.forget_upload(key));
    }

    fn stop(&self) {
        self.with_store((), Store::stop);
    }

    fn approve(&self, approval_id: &str, decision: ApprovalDecision) {
        self.with_store((), |store| store.approve(approval_id, decision));
    }

    fn agents(&self) -> AgentChoice {
        self.inner.try_borrow().map(|inner| inner.store.agents()).unwrap_or_default()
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
        self.with_store(FileFetch::Pending, |store| store.file(file_id))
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
}

#[cfg(test)]
mod tests;
