//! Live drawing for the user's pi-core assistant (feature `picore`): one WebSocket to pi-core,
//! whose `cad_*` tool calls run in a tab of this app, as pi-core's (no file on disk is reached
//! because of what pi-core sent; `cadcraft_engine::remote`).
//!
//! The socket lives on its own thread ([`socket`]); requests run one at a time on the egui
//! thread in [`Picore::drain`] ([`runner`]). Help ▸ Connect to pi-core… pairs this computer
//! ([`pairing`], [`host`]). An `open` by link and a large `save` move their file off the egui thread
//! and answer later ([`files`]).

mod backend;
mod chat;
mod drafts;
mod drawing_ref;
mod files;
mod host;
mod pairing;
mod protocol;
mod receipts;
mod runner;
mod socket;
mod token_store;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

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

/// What a `state` frame tells pi-core.
#[derive(Clone, Debug, PartialEq)]
struct State {
    can_edit: bool,
    active: bool,
    view: Option<protocol::View>,
}

impl State {
    /// The part of the state a `state` frame of `protocol` carries.
    fn as_sent_in(&self, protocol: u32) -> State {
        if protocol >= protocol::PROTOCOL_4 {
            return self.clone();
        }
        let view = if protocol >= protocol::PROTOCOL_2 { self.view.as_ref().map(protocol::View::without_drawing) } else { None };
        State { can_edit: self.can_edit, active: false, view }
    }
}

/// Region names a `state` carries at most, and characters per name: pi-core's limits.
const STATE_REGIONS: usize = 20;
const STATE_REGION_CHARS: usize = 40;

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
    /// What became of each request, for pi-core's `receipt` frames; outlives every connection.
    ledger: Arc<receipts::Ledger>,
    /// The state last sent on this connection.
    sent_state: Option<State>,
    /// The device token of the latest connect: a revoke names this token.
    token: String,
    /// The pi-core address of the latest connect (no trailing slash): file links and uploads go there.
    server: String,
    /// Downloads for `open` by link and uploads of large saves (PIH V06 B2c).
    files: files::Files,
    /// This process's window id, the same on every connection.
    window: String,
    /// The AI summary of the tab in view, for its `(uid, revision)`: counting walks every entity.
    ai_cache: Option<((u64, u64), Option<protocol::AiSummary>)>,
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

impl Picore {
    /// `window` names this window to pi-core (protocol 4) for as long as the process runs.
    pub fn new(ctx: egui::Context, window: String) -> Self {
        Self::with_timing(ctx, window, socket::Timing::default())
    }

    fn with_timing(ctx: egui::Context, window: String, timing: socket::Timing) -> Self {
        let repaint = ctx.clone();
        let files = files::Files::new(Arc::new(move || repaint.request_repaint()));
        Self::with_files(ctx, window, timing, files)
    }

    fn with_files(ctx: egui::Context, window: String, timing: socket::Timing, files: files::Files) -> Self {
        Picore {
            ctx,
            timing,
            shared: Arc::new(socket::Shared::new(PicoreStatus::Off)),
            link: None,
            runner: runner::Runner::default(),
            ledger: Arc::default(),
            sent_state: None,
            token: String::new(),
            server: String::new(),
            files,
            window,
            ai_cache: None,
            protocol: Arc::new(AtomicU32::new(protocol::PROTOCOL_LATEST)),
            on_revoked: None,
            dropped: false,
        }
    }

    /// Starts the socket thread for `server` (a pi-core address), replacing any connection.
    /// `name` is the computer's name in pi-core's device list; empty means this computer's own.
    pub fn connect(&mut self, server: &str, token: &str, name: &str) {
        self.disconnect();
        token.clone_into(&mut self.token);
        self.server = server.trim().trim_end_matches('/').to_owned();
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
        let config = socket::Config {
            url,
            token: token.to_owned(),
            name,
            timing: self.timing,
            protocol: self.protocol.clone(),
            window: self.window.clone(),
            ledger: self.ledger.clone(),
        };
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

    /// The device token this window connected with.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Live Draft v1: keeps each drawing's `idem` ledger and audit log under `root`
    /// ([`drafts`]); without one they stay in memory.
    pub fn set_drafts_root(&mut self, root: Option<std::path::PathBuf>) {
        self.runner.set_book(drafts::Book::new(root));
    }

    /// Runs once pi-core revokes this app's device token.
    pub fn on_revoked(&mut self, f: Box<dyn FnMut()>) {
        self.on_revoked = Some(f);
    }

    /// The tab in view, its drawing and what AI drew in it.
    fn view(&mut self, app: &CadApp) -> Option<protocol::View> {
        let doc = app.session.state().ok()?;
        let drawing = doc.drawing();
        let ai = match &self.ai_cache {
            Some((at, ai)) if *at == (doc.uid, doc.revision) => ai.clone(),
            _ => {
                let summary = cadcraft_engine::agent_summary(drawing);
                let ai = (summary.objects > 0 || !summary.regions.is_empty()).then(|| protocol::AiSummary {
                    objects: summary.objects,
                    regions: summary.regions.iter().take(STATE_REGIONS).map(|name| name.chars().take(STATE_REGION_CHARS).collect()).collect(),
                });
                self.ai_cache = Some(((doc.uid, doc.revision), ai.clone()));
                ai
            }
        };
        let drawing = drawing.agent.key.clone().map(|key| protocol::DrawingRef {
            key,
            saved: doc.agent_key_saved,
            path_hash: doc.path.as_deref().map(drawing_ref::path_hash),
        });
        Some(protocol::View { id: doc.uid.to_string(), title: doc.title.clone(), drawing, ai })
    }

    /// Tells pi-core when anything its protocol's `state` carries changed: `canEdit`, the focus,
    /// the tab in view, its title, its drawing or the AI work in it.
    fn send_state(&mut self, app: &CadApp, active: bool) {
        if self.link.is_none() {
            return;
        }
        let state = State { can_edit: can_edit(app), active, view: self.view(app) };
        self.shared.can_edit.store(state.can_edit, Ordering::Release);
        self.shared.active.store(active, Ordering::Release);
        self.shared.set_view(state.view.clone());
        let protocol = self.protocol.load(Ordering::Acquire);
        let changed = self.sent_state.as_ref().is_none_or(|sent| sent.as_sent_in(protocol) != state.as_sent_in(protocol));
        if changed && let Some(link) = &self.link {
            let _ = link.to_socket.send(socket::ToSocket::State { can_edit: state.can_edit, active, view: state.view.clone() });
            self.sent_state = Some(state);
        }
    }

    /// Each frame, on the egui thread: reports the state and the user's discards, then runs the
    /// requests that arrived, one at a time, and ends the agent turns pi-core says ended.
    pub fn drain(&mut self, app: &mut CadApp, ctx: &egui::Context) {
        let active = ctx.input(|input| input.viewport().focused).unwrap_or(false);
        self.send_state(app, active);
        if std::mem::take(&mut self.dropped) {
            self.runner.turns_cut(app);
        }
        self.runner.observe(app);
        // Taken even with no link, so the outbox never grows; the socket writes them on protocol 4 only.
        let discards = std::mem::take(&mut app.ai_discards);
        // Decisions made with no link are audited, not sent: pi-core lets such a draft expire.
        self.runner.decided(app);
        let Some(link) = &self.link else {
            self.runner.outbox.clear();
            // No connection to answer on: a file that came down goes, deleted, and its open never runs.
            while let Some((job, _)) = self.files.finished() {
                self.ledger.settle(&job.request.id, receipts::Outcome::Refused, Instant::now());
            }
            return;
        };
        for discard in discards {
            let _ = link.to_socket.send(socket::ToSocket::Discarded(discard));
        }
        let to_socket = link.to_socket.clone();
        let messages: Vec<socket::ToApp> = std::iter::from_fn(|| link.from_socket.try_recv().ok()).collect();
        let mut ran = false;
        let mut revoked = false;
        // Opens whose file has come down since the last frame. One that pi-core gave up on meanwhile (a timeout, a
        // dropped connection) does not open: the model was told it failed. Its file goes with it.
        while let Some((job, fetched)) = self.files.finished() {
            // Never opened: refused, as a request dropped before it ran.
            if !job.started().live() {
                self.ledger.settle(&job.request.id, receipts::Outcome::Refused, Instant::now());
                continue;
            }
            match fetched {
                Ok(file) => self.answer(app, ctx, &to_socket, &job, Some(file)),
                Err(message) => {
                    // Nothing was opened: refused, whatever the protocol says of `edited`.
                    self.ledger.settle(&job.request.id, receipts::Outcome::Refused, Instant::now());
                    let reply = protocol::Reply::Done { result: runner::error_result(&message), file: None };
                    let _ = to_socket.send(socket::ToSocket::Reply {
                        id: job.request.id.clone(),
                        reply,
                        drawing: None,
                        edited: None,
                        revision: None,
                        draft: false,
                    });
                }
            }
            ran = true;
        }
        for message in messages {
            match message {
                socket::ToApp::Job(job) => {
                    if !job.begin() {
                        continue;
                    }
                    // `open` by link: the file comes down on a thread of its own, and the open runs on a later frame.
                    match files::open_link(&job.request) {
                        Ok(None) => self.answer(app, ctx, &to_socket, &job, None),
                        Ok(Some(file_link)) => {
                            let fetched = self.files.fetch(&self.server, &self.token, file_link, job, to_socket.clone(), self.ledger.clone());
                            if let Err((job, reply)) = fetched {
                                self.ledger.settle(&job.request.id, runner::outcome_of(&reply, None), Instant::now());
                                let _ = to_socket.send(socket::ToSocket::Reply {
                                    id: job.request.id.clone(),
                                    reply,
                                    drawing: None,
                                    edited: None,
                                    revision: None,
                                    draft: false,
                                });
                            }
                            continue;
                        }
                        Err(message) => {
                            let reply = protocol::Reply::refused(protocol::ErrorCode::BadRequest, message);
                            self.ledger.settle(&job.request.id, runner::outcome_of(&reply, None), Instant::now());
                            let _ = to_socket.send(socket::ToSocket::Reply {
                                id: job.request.id.clone(),
                                reply,
                                drawing: None,
                                edited: None,
                                revision: None,
                                draft: false,
                            });
                            continue;
                        }
                    }
                    ran = true;
                }
                socket::ToApp::Revoked => {
                    self.runner.turns_cut(app);
                    revoked = true;
                }
                socket::ToApp::Connected => {
                    self.runner.turns_cut(app);
                    self.runner.repropose(app);
                }
                socket::ToApp::Replaced => self.runner.turns_cut(app),
                socket::ToApp::TurnEnd { session, status, draft } => self.runner.turn_end(app, &session, status, draft),
                socket::ToApp::DraftDecide { id, turn, model, decision, preview_hash } => {
                    let asked = runner::Asked { id: &id, run: &turn, model: model.as_deref(), decision, preview_hash: &preview_hash };
                    self.runner.draft_decide(app, asked);
                }
            }
        }
        // Live Draft v1: the decisions and drafts of this frame, after the replies.
        self.runner.decided(app);
        for frame in self.runner.outbox.drain(..) {
            let _ = to_socket.send(socket::ToSocket::Frame(frame));
        }
        // `new_drawing` and `open` change the tab in view, and edits the AI work in it.
        if ran {
            self.send_state(app, active);
        }
        if revoked {
            self.link = None;
            if let Some(on_revoked) = &mut self.on_revoked {
                on_revoked();
            }
        }
    }

    /// Runs `job` (an `open` by link with its file `fetched`) and sends its reply: at once, or from the thread of a
    /// `render` or of a save's upload once it is done.
    fn answer(
        &mut self,
        app: &mut CadApp,
        ctx: &egui::Context,
        to_socket: &Sender<socket::ToSocket>,
        job: &socket::Job,
        fetched: Option<files::TempFile>,
    ) {
        let request = &job.request;
        let answer = self.runner.run_with(app, ctx, job.protocol, request, fetched);
        let busy = matches!(answer.reply, protocol::Reply::Refused { error: protocol::ErrorCode::Busy, .. });
        let tab = answer.drawing;
        let drawing = tab.map(|uid| uid.to_string());
        let edited = answer.edited;
        let revision = answer.revision;
        let draft = answer.draft;
        let id = request.id.clone();
        let to_socket = to_socket.clone();
        match (answer.replay, answer.render) {
            // A resent draft write: the reply it got, and nothing ran.
            (Some(recorded), _) => {
                let edited = runner::replay_edited(&recorded);
                self.ledger.settle(&id, receipts::Outcome::Applied { edited }, Instant::now());
                let _ = to_socket.send(socket::ToSocket::Replayed { id, recorded });
            }
            (None, Some(render)) => {
                let ledger = self.ledger.clone();
                render.spawn(move |result| {
                    let reply = protocol::Reply::Done { result: cadcraft_mcp::render_content(result), file: None };
                    ledger.settle(&id, runner::outcome_of(&reply, edited), Instant::now());
                    let _ = to_socket.send(socket::ToSocket::Reply { id, reply, drawing, edited, revision, draft });
                });
            }
            (None, None) => match files::split_upload(request, answer.reply) {
                // Settled by the upload thread, with the reply it sends.
                Ok(saved) => {
                    let device = files::Device { server: self.server.clone(), token: self.token.clone(), window: self.window.clone() };
                    let requested =
                        files::Requested { drawing, edited, revision, draft, ran: true, ..files::Requested::of(job, to_socket, self.ledger.clone()) };
                    self.files.upload(device, request.session.clone(), saved, requested);
                }
                Err(reply) => {
                    // Settled before the reply goes out, so a receipt asked after a lost reply finds it.
                    self.ledger.settle(&id, runner::outcome_of(&reply, edited), Instant::now());
                    let _ = to_socket.send(socket::ToSocket::Reply { id, reply, drawing, edited, revision, draft });
                }
            },
        }
        // A refused call drew nothing: the user hears what the AI waits for instead.
        if busy {
            if let Some(command) = runner::users_command(app) {
                cadcraft_ui_egui::picore::waiting(app, &command);
            }
        } else if runner::changes_drawing(&request.tool, &request.arguments) {
            cadcraft_ui_egui::picore::drawing(app, tab);
        }
        ctx.request_repaint();
    }
}
