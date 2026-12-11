//! The desktop's [`PicoreHost`] (Help ▸ Connect to pi-core…): pairs on a worker thread, keeps the
//! device token, and holds the [`Picore`] connection that the app drains every frame, and the
//! assistant panel's chat connection, which follows the device's server and token.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::picore::{PicoreHost, Problem, Status};

use super::chat::DesktopAssistant;
use super::drawing_ref::window_id;
use super::pairing::{self, Opener};
use super::token_store::{Device, TokenStore};
use super::{Picore, PicoreStatus, socket};

/// The eframe storage key of the pi-core address (decision 11).
pub const SERVER_KEY: &str = "picore.server";

struct Pairing {
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Device, Problem>>,
}

struct Inner {
    picore: Picore,
    server: String,
    pairing: Option<Pairing>,
    /// Why the last pairing failed, until the next Connect or Disconnect.
    problem: Option<Problem>,
    /// The pi-core account of the token in use.
    email: String,
}

pub struct DesktopPicore {
    inner: RefCell<Inner>,
    assistant: Rc<DesktopAssistant>,
    store: Arc<dyn TokenStore>,
    open: Opener,
    ctx: egui::Context,
    /// This process's window id, for the chat socket as for the device socket.
    window: String,
    /// Set when pi-core revoked the device token; handled after the drain that saw it.
    revoked: Rc<Cell<bool>>,
}

fn normalize(server: &str) -> String {
    server.trim().trim_end_matches('/').to_owned()
}

impl DesktopPicore {
    pub fn new(ctx: egui::Context, store: Arc<dyn TokenStore>, open: Opener, server: &str) -> Self {
        // One per process: each UbotCAD window is its own process.
        let window = window_id();
        let mut picore = Picore::new(ctx.clone(), window.clone());
        let assistant = Rc::new(DesktopAssistant::new(ctx.clone()));
        let revoked = Rc::new(Cell::new(false));
        let seen = revoked.clone();
        picore.on_revoked(Box::new(move || seen.set(true)));
        let inner = Inner { picore, server: normalize(server), pairing: None, problem: None, email: String::new() };
        DesktopPicore { inner: RefCell::new(inner), assistant, store, open, ctx, window, revoked }
    }

    /// Connects without asking when a token is stored for the current address.
    pub fn resume(&self) {
        let device = match self.store.load() {
            Ok(Some(device)) => device,
            Ok(None) => return,
            Err(e) => {
                log::warn!("pi-core: {e}");
                return;
            }
        };
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        // A token goes only to the server that issued it.
        if inner.server.is_empty() || device.server != inner.server {
            return;
        }
        self.connect_with(&mut inner, device);
    }

    fn connect_with(&self, inner: &mut Inner, device: Device) {
        inner.picore.connect(&device.server, &device.token, "");
        self.assistant.connect(&device.server, &device.token, &self.window);
        inner.email = device.email;
    }

    /// Each frame, before [`Self::drain`]: a finished pairing connects.
    pub fn poll(&self) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        let Some(pairing) = &inner.pairing else { return };
        let outcome = match pairing.result.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Problem::Denied),
        };
        inner.pairing = None;
        match outcome {
            Ok(device) => self.connect_with(&mut inner, device),
            Err(problem) => inner.problem = Some(problem),
        }
    }

    pub fn drain(&self, app: &mut CadApp, ctx: &egui::Context) {
        let replaced = match self.inner.try_borrow_mut() {
            Ok(mut inner) => {
                inner.picore.drain(app, ctx);
                if self.revoked.take() {
                    self.after_revoke(&mut inner);
                }
                inner.picore.status() == PicoreStatus::Replaced
            }
            Err(_) => false,
        };
        // The panel's "use this window": connecting again takes the device socket back.
        if self.assistant.update(app, replaced) {
            self.resume();
        }
    }

    /// Several windows share this computer's one stored token: when another window paired again,
    /// pi-core revoked the token this one held, and both sockets move to the new token. Only this
    /// window's own token is forgotten.
    fn after_revoke(&self, inner: &mut Inner) {
        let stored = match self.store.load() {
            Ok(stored) => stored,
            Err(e) => {
                log::warn!("pi-core: {e}");
                None
            }
        };
        match stored {
            Some(device) if device.token != inner.picore.token() && device.server == inner.server => self.connect_with(inner, device),
            stored => {
                if stored.is_some_and(|device| device.token == inner.picore.token())
                    && let Err(e) = self.store.clear()
                {
                    log::error!("pi-core: the revoked device token could not be removed: {e}");
                }
                self.assistant.disconnect();
            }
        }
    }

    fn stop_pairing(inner: &mut Inner) {
        if let Some(pairing) = inner.pairing.take() {
            pairing.cancel.store(true, Ordering::SeqCst);
        }
    }
}

impl PicoreHost for DesktopPicore {
    fn status(&self) -> Status {
        // Only while this thread is inside `drain`, which draws nothing.
        let Ok(inner) = self.inner.try_borrow() else { return Status::Connecting };
        if inner.pairing.is_some() {
            return Status::Pairing;
        }
        if let Some(problem) = &inner.problem {
            return Status::Failed(problem.clone());
        }
        match inner.picore.status() {
            PicoreStatus::Off => Status::Off,
            PicoreStatus::Connecting => Status::Connecting,
            PicoreStatus::Connected { email_or_name } => {
                Status::Connected { account: if inner.email.is_empty() { email_or_name } else { inner.email.clone() } }
            }
            PicoreStatus::Revoked => Status::Revoked,
            PicoreStatus::Replaced => Status::Replaced,
            PicoreStatus::Failed(reason) => Status::Failed(Problem::Connection(reason)),
        }
    }

    fn server(&self) -> String {
        self.inner.try_borrow().map(|inner| inner.server.clone()).unwrap_or_default()
    }

    fn connect(&self, server: &str) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        Self::stop_pairing(&mut inner);
        let server = normalize(server);
        inner.server.clone_from(&server);
        inner.problem = None;
        if socket::ws_url(&server).is_err() {
            inner.problem = Some(Problem::Address);
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel(1);
        let (store, open, ctx, cancelled) = (self.store.clone(), self.open.clone(), self.ctx.clone(), cancel.clone());
        let spawned = std::thread::Builder::new().name("picore-pairing".into()).spawn(move || {
            let result = pairing::pair(&server, "", &open, store.as_ref(), &cancelled, pairing::WAIT);
            // Disconnect pressed while the code was being exchanged: the token it kept is not wanted.
            if cancelled.load(Ordering::SeqCst) && result.is_ok() {
                let _ = store.clear();
            }
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => inner.pairing = Some(Pairing { cancel, result: rx }),
            Err(e) => {
                log::error!("pi-core: pairing did not start: {e}");
                inner.problem = Some(Problem::NoPort);
            }
        }
    }

    fn disconnect(&self) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else { return };
        Self::stop_pairing(&mut inner);
        inner.problem = None;
        inner.email.clear();
        inner.picore.disconnect();
        self.assistant.disconnect();
        if let Err(e) = self.store.clear() {
            log::error!("pi-core: the device token could not be removed: {e}");
            inner.problem = Some(Problem::Store);
        }
    }
}

/// Gives `app` Help ▸ Connect to pi-core… and connects with a stored token.
pub fn install(app: &mut CadApp, ctx: &egui::Context, server: &str, config_dir: Option<&std::path::Path>) -> Option<Rc<DesktopPicore>> {
    #[cfg(windows)]
    let store: Result<Arc<dyn TokenStore>, String> = {
        super::token_store::KeyringStore::open().map(|store| Arc::new(store) as Arc<dyn TokenStore>)
    };
    #[cfg(not(windows))]
    let store: Result<Arc<dyn TokenStore>, String> = config_dir
        .map(|dir| Arc::new(super::token_store::FileStore::new(dir.join("picore-token.json"))) as Arc<dyn TokenStore>)
        .ok_or_else(|| "no settings folder".to_owned());
    let store = match store {
        Ok(store) => store,
        Err(e) => {
            log::error!("pi-core: no place to keep the device token ({e}); live drawing is off");
            return None;
        }
    };
    let open: Opener = Arc::new(|url: &str| open::that(url).map_err(|e| e.to_string()));
    let host = Rc::new(DesktopPicore::new(ctx.clone(), store, open, server));
    // Live Draft v1's ledger and audit log, per drawing, beside the app's other settings.
    if let Ok(mut inner) = host.inner.try_borrow_mut() {
        inner.picore.set_drafts_root(config_dir.map(|dir| dir.join("picore").join("drafts")));
    }
    host.resume();
    app.services.picore = Some(host.clone());
    app.services.assistant = Some(host.assistant.clone());
    Some(host)
}
