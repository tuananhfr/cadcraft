//! Live drawing for the user's pi-core assistant (feature `picore`): one WebSocket to pi-core,
//! whose `cad_*` tool calls run in a tab of this app, as pi-core's (no file on disk is reached
//! because of what pi-core sent; `cadcraft_engine::remote`).
//!
//! The socket lives on its own thread ([`socket`]); requests run one at a time on the egui
//! thread in [`Picore::drain`] ([`runner`]). Help ▸ Connect to pi-core… pairs this computer
//! ([`pairing`], [`host`]).

mod backend;
mod chat;
mod host;
mod pairing;
mod protocol;
mod runner;
mod socket;
mod token_store;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};

use cadcraft_ui_egui::CadApp;

pub use host::{DesktopPicore, SERVER_KEY, install};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PicoreStatus {
    Off,
    Connecting,
    Connected {
        email_or_name: String,
    },
    Revoked,
    /// Another window connected with this computer's token; this one stopped and keeps the token.
    Replaced,
    Failed(String),
}

/// The open connection: requests coming in, replies going out.
struct Link {
    to_socket: Sender<socket::ToSocket>,
    from_socket: Receiver<socket::ToApp>,
}

pub struct Picore {
    ctx: egui::Context,
    timing: socket::Timing,
    /// Replaced on each connect, so a thread still winding down cannot change what is shown.
    shared: Arc<socket::Shared>,
    link: Option<Link>,
    runner: runner::Runner,
    /// The `canEdit` last sent on this connection.
    sent_can_edit: Option<bool>,
    on_revoked: Option<Box<dyn FnMut()>>,
}

/// Whether pi-core may edit drawings in this app: as the licence allows, or always without one.
fn can_edit(app: &CadApp) -> bool {
    app.services.account.as_ref().is_none_or(|account| {
        let summary = account.summary();
        summary.signed_in && summary.refused.is_none()
    })
}

impl Picore {
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_timing(ctx, socket::Timing::default())
    }

    fn with_timing(ctx: egui::Context, timing: socket::Timing) -> Self {
        Picore {
            ctx,
            timing,
            shared: Arc::new(socket::Shared::new(PicoreStatus::Off)),
            link: None,
            runner: runner::Runner::default(),
            sent_can_edit: None,
            on_revoked: None,
        }
    }

    /// Starts the socket thread for `server` (a pi-core address), replacing any connection.
    /// `name` is the computer's name in pi-core's device list; empty means this computer's own.
    pub fn connect(&mut self, server: &str, token: &str, name: &str) {
        self.disconnect();
        let url = match socket::ws_url(server) {
            Ok(url) => url,
            Err(message) => {
                self.shared.set_status(PicoreStatus::Failed(message));
                return;
            }
        };
        let name = if name.trim().is_empty() { socket::computer_name() } else { name.trim().chars().take(64).collect() };
        let shared = Arc::new(socket::Shared::new(PicoreStatus::Connecting));
        let (to_socket, socket_rx) = std::sync::mpsc::channel();
        let (socket_tx, from_socket) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        let config = socket::Config { url, token: token.to_owned(), name, timing: self.timing };
        socket::start(config, shared.clone(), socket_tx, socket_rx, Arc::new(move || ctx.request_repaint()));
        self.shared = shared;
        self.link = Some(Link { to_socket, from_socket });
        self.sent_can_edit = None;
    }

    pub fn disconnect(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = link.to_socket.send(socket::ToSocket::Stop);
        }
        self.shared = Arc::new(socket::Shared::new(PicoreStatus::Off));
    }

    pub fn status(&self) -> PicoreStatus {
        self.shared.status()
    }

    /// Runs once pi-core revokes this app's device token.
    pub fn on_revoked(&mut self, f: Box<dyn FnMut()>) {
        self.on_revoked = Some(f);
    }

    /// Each frame, on the egui thread: tells pi-core when `canEdit` changes, then runs the
    /// requests that arrived, one at a time.
    pub fn drain(&mut self, app: &mut CadApp, ctx: &egui::Context) {
        let Some(link) = &self.link else { return };
        let editable = can_edit(app);
        self.shared.can_edit.store(editable, Ordering::Release);
        if self.sent_can_edit != Some(editable) {
            let _ = link.to_socket.send(socket::ToSocket::State(editable));
            self.sent_can_edit = Some(editable);
        }
        let mut revoked = false;
        while let Ok(message) = link.from_socket.try_recv() {
            match message {
                socket::ToApp::Job(job) => {
                    if !job.begin() {
                        continue;
                    }
                    let request = &job.request;
                    let reply = self.runner.run(app, ctx, &request.session, &request.tool, &request.arguments);
                    let _ = link.to_socket.send(socket::ToSocket::Reply { id: request.id.clone(), reply });
                    cadcraft_ui_egui::picore::drawing(app);
                    ctx.request_repaint();
                }
                socket::ToApp::Revoked => revoked = true,
            }
        }
        if revoked {
            self.link = None;
            if let Some(on_revoked) = &mut self.on_revoked {
                on_revoked();
            }
        }
    }
}
