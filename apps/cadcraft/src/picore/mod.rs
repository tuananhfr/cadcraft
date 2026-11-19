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
use std::sync::atomic::{AtomicU32, Ordering};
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
    /// The `canEdit` and tab in view last sent on this connection.
    sent_state: Option<(bool, Option<protocol::View>)>,
    /// Kept across connections: a protocol a server refused is not asked for again.
    protocol: Arc<AtomicU32>,
    on_revoked: Option<Box<dyn FnMut()>>,
    /// The connection was dropped here: no `turn_end` comes for the turns it left open, and the
    /// next frame ends them.
    dropped: bool,
}

/// Whether pi-core may edit drawings in this app: as the licence allows, or always without one.
fn can_edit(app: &CadApp) -> bool {
    app.services.account.as_ref().is_none_or(|account| {
        let summary = account.summary();
        summary.signed_in && summary.refused.is_none()
    })
}

fn view(app: &CadApp) -> Option<protocol::View> {
    app.session.state().ok().map(|doc| protocol::View { id: doc.uid.to_string(), title: doc.title.clone() })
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
            sent_state: None,
            protocol: Arc::new(AtomicU32::new(protocol::PROTOCOL_LATEST)),
            on_revoked: None,
            dropped: false,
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
        let config = socket::Config { url, token: token.to_owned(), name, timing: self.timing, protocol: self.protocol.clone() };
        socket::start(config, shared.clone(), socket_tx, socket_rx, Arc::new(move || ctx.request_repaint()));
        self.shared = shared;
        self.link = Some(Link { to_socket, from_socket });
        self.sent_state = None;
    }

    pub fn disconnect(&mut self) {
        if let Some(link) = self.link.take() {
            let _ = link.to_socket.send(socket::ToSocket::Stop);
            self.dropped = true;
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

    /// Tells pi-core when `canEdit`, the tab in view or its title changed.
    fn send_state(&mut self, app: &CadApp) {
        let Some(link) = &self.link else { return };
        let state = (can_edit(app), view(app));
        self.shared.can_edit.store(state.0, Ordering::Release);
        self.shared.set_view(state.1.clone());
        let changed = self.sent_state.as_ref().is_none_or(|(sent_edit, sent_view)| {
            // Protocol 1 has no view to report.
            *sent_edit != state.0 || (self.protocol.load(Ordering::Acquire) >= protocol::PROTOCOL_2 && *sent_view != state.1)
        });
        if changed {
            let _ = link.to_socket.send(socket::ToSocket::State { can_edit: state.0, view: state.1.clone() });
            self.sent_state = Some(state);
        }
    }

    /// Each frame, on the egui thread: reports the state, then runs the requests that arrived,
    /// one at a time, and ends the agent turns pi-core says ended.
    pub fn drain(&mut self, app: &mut CadApp, ctx: &egui::Context) {
        self.send_state(app);
        if std::mem::take(&mut self.dropped) {
            self.runner.turns_cut(app);
        }
        self.runner.observe(app);
        let Some(link) = &self.link else { return };
        let mut ran = false;
        let mut revoked = false;
        while let Ok(message) = link.from_socket.try_recv() {
            match message {
                socket::ToApp::Job(job) => {
                    if !job.begin() {
                        continue;
                    }
                    let request = &job.request;
                    let answer = self.runner.run(app, ctx, job.protocol, request);
                    let tab = answer.drawing;
                    let drawing = tab.map(|uid| uid.to_string());
                    let id = request.id.clone();
                    match answer.render {
                        Some(job) => {
                            let to_socket = link.to_socket.clone();
                            job.spawn(move |result| {
                                let reply = protocol::Reply::Done { result: cadcraft_mcp::render_content(result), file: None };
                                let _ = to_socket.send(socket::ToSocket::Reply { id, reply, drawing });
                            });
                        }
                        None => {
                            let _ = link.to_socket.send(socket::ToSocket::Reply { id, reply: answer.reply, drawing });
                        }
                    }
                    if runner::changes_drawing(&request.tool, &request.arguments) {
                        cadcraft_ui_egui::picore::drawing(app, tab);
                    }
                    ctx.request_repaint();
                    ran = true;
                }
                socket::ToApp::Revoked => {
                    self.runner.turns_cut(app);
                    revoked = true;
                }
                socket::ToApp::Connected | socket::ToApp::Replaced => self.runner.turns_cut(app),
                socket::ToApp::TurnEnd { session } => self.runner.turn_end(app, &session),
            }
        }
        // `new_drawing` and `open` change the tab in view.
        if ran {
            self.send_state(app);
        }
        if revoked {
            self.link = None;
            if let Some(on_revoked) = &mut self.on_revoked {
                on_revoked();
            }
        }
    }
}
