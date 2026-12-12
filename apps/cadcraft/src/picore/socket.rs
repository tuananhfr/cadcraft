//! The pi-core WebSocket, on its own thread: connects with the device token, says hello, hands
//! each `req` to the egui thread and sends back its reply, or `timeout` once the reply limit has
//! passed (the request runs on the egui thread, so it cannot be interrupted; its late result is
//! dropped). Reconnects with backoff until stopped, revoked or replaced. Speaks protocol 6 until a
//! server that predates it refuses the hello, then one protocol lower each time, for the life of
//! the [`Config::protocol`]. Every connection says hello with the same window id. A request whose file is being
//! downloaded or uploaded (PIH V06 B2c) sends `progress` frames instead, and waits up to [`Timing::transfer`] from
//! when it arrived. What became of each request goes in the window's [`Ledger`], which this thread reads to answer
//! `receipt` frames at once, even while the egui thread is busy.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cadcraft_engine::live_draft::Decision;
use cadcraft_ui_egui::AiDiscard;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, HandshakeError, Message, Utf8Bytes, WebSocket};

use super::PicoreStatus;
use super::protocol::{
    self, ErrorCode, PROTOCOL_1, PROTOCOL_2, PROTOCOL_4, PROTOCOL_5, PROTOCOL_6, PROTOCOL_LATEST, Reply, Request, ServerFrame, TurnStatus, View,
};
use super::receipts::{Ledger, Outcome};

/// Largest WebSocket message either way: a 50 MiB file in base64 plus the frame around it.
pub const MAX_MESSAGE_BYTES: usize = 72 * 1024 * 1024;
/// pi-core closes a revoked or replaced device's socket with this code, after `bye`.
const CLOSE_REVOKED: u16 = 4401;
/// A pi-core that predates the hello's protocol closes it with this code.
const CLOSE_POLICY: u16 = 1008;
/// Only a refusal this soon after a hello means the server speaks an older protocol.
const DOWNGRADE_WINDOW: Duration = Duration::from_secs(2);
/// How long a read waits before the thread looks at replies, state changes and timeouts.
const POLL: Duration = Duration::from_millis(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
/// Requests waiting for the egui thread; a server that sends more gets `busy`.
const MAX_PENDING: usize = 64;
/// A transfer gives up at [`Timing::transfer`] with its own error reply; the socket's `timeout` comes this much later,
/// only for one that could not.
const TRANSFER_GRACE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub reply: Duration,
    pub backoff_start: Duration,
    pub backoff_max: Duration,
    /// No frame for this long means the connection is dead: a dropped network sends nothing to read.
    pub idle: Duration,
    /// Nothing sent for this long sends a ping, so the gateway and proxies see the app is alive.
    pub ping: Duration,
    /// How long a request with a file transfer running may take from when it arrived, in place of `reply`.
    pub transfer: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            reply: Duration::from_secs(60),
            backoff_start: Duration::from_secs(1),
            backoff_max: Duration::from_secs(30),
            // Two and a half of the gateway's 30 s pings.
            idle: Duration::from_secs(75),
            ping: Duration::from_secs(30),
            transfer: TRANSFER_LIMIT,
        }
    }
}

/// pi-core's own limit on a request with a transfer (`DEVICE_LINK_TTL_MS`).
pub const TRANSFER_LIMIT: Duration = Duration::from_secs(15 * 60);

const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const DROPPED: u8 = 2;

/// A request for the egui thread.
pub struct Job {
    pub request: Request,
    /// The protocol of the connection it came on.
    pub protocol: u32,
    /// When the socket read it: a transfer's 15 minutes count from here.
    pub arrived: Instant,
    state: Arc<AtomicU8>,
}

impl Job {
    /// False when the request timed out while queued: pi-core was told so, and must not see it run.
    pub fn begin(&self) -> bool {
        self.state.compare_exchange(QUEUED, STARTED, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    /// Whether pi-core still waits for this started request, for work that answers it later (PIH V06 B2c).
    pub fn started(&self) -> Started {
        Started(self.state.clone())
    }

    /// A request already begun, as if it came on a connection of `protocol`.
    #[cfg(test)]
    pub fn running(request: Request, protocol: u32) -> Box<Job> {
        Box::new(Job { request, protocol, arrived: Instant::now(), state: Arc::new(AtomicU8::new(STARTED)) })
    }
}

/// A started request's state, seen from a thread that answers it later.
#[derive(Clone, Debug)]
pub struct Started(Arc<AtomicU8>);

impl Started {
    /// False once the request timed out or its connection ended: pi-core was told it failed, so it must not run
    /// now, and its reply would go nowhere.
    pub fn live(&self) -> bool {
        self.0.load(Ordering::Acquire) == STARTED
    }

    /// Ends it as the socket does on a timeout.
    #[cfg(test)]
    pub fn drop_it(&self) {
        self.0.store(DROPPED, Ordering::Release);
    }
}

/// Keeps a request that has not started from ever running; false when it already started.
fn drop_queued(state: &AtomicU8) -> bool {
    state.compare_exchange(QUEUED, DROPPED, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

/// pi-core gave up on `id` (a timeout, or its connection ended). Not started: it never runs, and is refused. Started:
/// it stops being [`Started::live`], so a file transfer that would answer it later ends (PIH V06 B2c); it settles in
/// the ledger when it ends.
fn give_up(id: &str, state: &AtomicU8, ledger: &Ledger, now: Instant) {
    if drop_queued(state) {
        ledger.settle(id, Outcome::Refused, now);
    } else {
        state.store(DROPPED, Ordering::Release);
    }
}

pub enum ToApp {
    Job(Box<Job>),
    Revoked,
    /// A connection said hello: any agent turn of an earlier connection will never see its `turn_end`.
    Connected,
    /// Another window took over this computer's token: no `turn_end` comes any more.
    Replaced,
    /// `status`: protocol 4 only; `draft`: the turn's drafts are proposed (Live Draft v1).
    TurnEnd {
        session: String,
        status: Option<TurnStatus>,
        draft: bool,
    },
    /// Live Draft v1: pi-core's chat card decides a draft. AI Draft v2: `id` is echoed in the
    /// answer; `model` names the draft's tab.
    DraftDecide {
        id: String,
        turn: String,
        model: Option<String>,
        decision: Decision,
        preview_hash: String,
    },
}

pub enum ToSocket {
    /// `drawing`: the tab the request ran on, sent from protocol 2; `edited`: whether it changed
    /// the drawing, sent from protocol 5; `revision`: the drawing's revision, sent from protocol 6,
    /// or with a `draft` (Live Draft v1) from protocol 4.
    Reply {
        id: String,
        reply: Reply,
        drawing: Option<String>,
        edited: Option<bool>,
        revision: Option<u64>,
        draft: bool,
    },
    /// Live Draft v1: the reply recorded for a request's `idem`, sent again with `replayed: true`.
    Replayed {
        id: String,
        recorded: serde_json::Value,
    },
    /// Live Draft v1: a `draft` or `draft_decided` frame; written only to a protocol-4 connection.
    Frame(String),
    State {
        can_edit: bool,
        active: bool,
        view: Option<View>,
    },
    /// Written only to a protocol-4 connection.
    Discarded(AiDiscard),
    /// A request's file transfer is running: `bytes` of `total` so far. From the first one on, the request waits up
    /// to [`Timing::transfer`] from when it arrived instead of [`Timing::reply`].
    Progress {
        id: String,
        bytes: u64,
        total: u64,
    },
    Stop,
}

/// What the socket thread and the egui thread both see.
pub struct Shared {
    status: Mutex<PicoreStatus>,
    /// The hello's `canEdit`; the egui thread keeps it current.
    pub can_edit: AtomicBool,
    /// The window has the OS focus, for the `state` after each protocol-4 hello.
    pub active: AtomicBool,
    /// The tab in view, for the `state` after each protocol-2 hello; the egui thread keeps it current.
    view: Mutex<Option<View>>,
}

impl Shared {
    pub fn new(status: PicoreStatus) -> Self {
        Shared { status: Mutex::new(status), can_edit: AtomicBool::new(false), active: AtomicBool::new(false), view: Mutex::new(None) }
    }
    pub fn view(&self) -> Option<View> {
        self.view.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
    pub fn set_view(&self, view: Option<View>) {
        *self.view.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = view;
    }
    pub fn status(&self) -> PicoreStatus {
        self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
    pub fn set_status(&self, status: PicoreStatus) {
        *self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = status;
    }
}

pub struct Config {
    pub url: String,
    pub token: String,
    pub name: String,
    pub timing: Timing,
    /// The protocol to say hello with; lowered by one each time a server refuses it.
    pub protocol: Arc<AtomicU32>,
    /// This window's id (protocol 4): pi-core replaces only a socket of the same window.
    pub window: String,
    /// The window's, kept across connections.
    pub ledger: Arc<Ledger>,
}

/// The WebSocket URL of a pi-core server address. Plain `ws://` only to this computer (dev and tests).
pub fn ws_url(server: &str) -> Result<String, String> {
    let server = server.trim().trim_end_matches('/');
    if let Some(rest) = server.strip_prefix("https://").filter(|rest| !rest.is_empty()) {
        return Ok(format!("wss://{rest}/api/cad-device/ws"));
    }
    if let Some(rest) = server.strip_prefix("http://") {
        let authority = rest.split('/').next().unwrap_or("");
        let host = match authority.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or(""),
            None => authority.split(':').next().unwrap_or(""),
        };
        if ["127.0.0.1", "localhost", "::1"].contains(&host) {
            return Ok(format!("ws://{rest}/api/cad-device/ws"));
        }
    }
    Err(format!("The pi-core address must start with https:// ({server})"))
}

/// Starts the socket thread; it runs until `Stop`, until `from_app` is dropped, or until revoked.
pub fn start(config: Config, shared: Arc<Shared>, to_app: Sender<ToApp>, from_app: Receiver<ToSocket>, wake: Arc<dyn Fn() + Send + Sync>) {
    let status = shared.clone();
    let spawned = std::thread::Builder::new().name("picore".into()).spawn(move || run(&config, &shared, &to_app, &from_app, wake.as_ref()));
    if let Err(error) = spawned {
        status.set_status(PicoreStatus::Failed(error.to_string()));
    }
}

enum End {
    Stop,
    Revoked,
    /// Another window connected with the same token: it stays valid, so it is kept.
    Replaced,
    /// The server refused the hello: it predates that protocol, so the next hello says `to`.
    Downgrade {
        to: u32,
    },
    Lost {
        reason: String,
        greeted: bool,
    },
}

fn lost(reason: impl std::fmt::Display, greeted: bool) -> End {
    End::Lost { reason: reason.to_string(), greeted }
}

fn run(config: &Config, shared: &Shared, to_app: &Sender<ToApp>, from_app: &Receiver<ToSocket>, wake: &(dyn Fn() + Send + Sync)) {
    let mut backoff = config.timing.backoff_start;
    loop {
        shared.set_status(PicoreStatus::Connecting);
        wake();
        match connection(config, shared, to_app, from_app, wake) {
            End::Stop => return,
            End::Revoked => {
                shared.set_status(PicoreStatus::Revoked);
                let _ = to_app.send(ToApp::Revoked);
                wake();
                return;
            }
            End::Replaced => {
                let _ = to_app.send(ToApp::Replaced);
                shared.set_status(PicoreStatus::Replaced);
                wake();
                return;
            }
            End::Downgrade { to } => {
                log::info!("pi-core: the server does not speak this protocol; trying protocol {to}");
                config.protocol.store(to, Ordering::Release);
                continue;
            }
            End::Lost { reason, greeted } => {
                log::warn!("pi-core: {reason}");
                shared.set_status(PicoreStatus::Failed(reason));
                wake();
                // A connection that worked starts the backoff over.
                if greeted {
                    backoff = config.timing.backoff_start;
                }
            }
        }
        if stopped_while_waiting(from_app, backoff) {
            return;
        }
        backoff = backoff.saturating_mul(2).min(config.timing.backoff_max);
    }
}

/// Waits `delay` for a `Stop`; replies and state changes for a lost connection are dropped.
fn stopped_while_waiting(from_app: &Receiver<ToSocket>, delay: Duration) -> bool {
    let until = Instant::now() + delay;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match from_app.recv_timeout(left) {
            Ok(ToSocket::Stop) | Err(RecvTimeoutError::Disconnected) => return true,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => return false,
        }
    }
}

fn tcp_connect(uri: &tungstenite::http::Uri) -> std::io::Result<TcpStream> {
    let host = uri.host().unwrap_or("").trim_start_matches('[').trim_end_matches(']');
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, format!("cannot resolve {host}"));
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn connection(config: &Config, shared: &Shared, to_app: &Sender<ToApp>, from_app: &Receiver<ToSocket>, wake: &(dyn Fn() + Send + Sync)) -> End {
    let mut request = match config.url.as_str().into_client_request() {
        Ok(request) => request,
        Err(error) => return lost(error, false),
    };
    let Ok(bearer) = HeaderValue::from_str(&format!("Bearer {}", config.token)) else { return lost("the device token is not valid", false) };
    request.headers_mut().insert(AUTHORIZATION, bearer);
    let tcp = match tcp_connect(request.uri()) {
        Ok(tcp) => tcp,
        Err(error) => return lost(error, false),
    };
    let _ = tcp.set_nodelay(true);
    if let Err(error) = tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).and_then(|()| tcp.set_write_timeout(Some(WRITE_TIMEOUT))) {
        return lost(error, false);
    }
    let limits = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE_BYTES)).max_frame_size(Some(MAX_MESSAGE_BYTES));
    let mut socket = match tungstenite::client_tls_with_config(request, tcp, Some(limits), None) {
        Ok((socket, _)) => socket,
        // The token was revoked or never valid: connecting again cannot help.
        Err(HandshakeError::Failure(Error::Http(response))) if response.status() == 401 => return End::Revoked,
        Err(error) => return lost(error, false),
    };
    // A short read timeout lets one thread both wait for frames and send replies. Set on the
    // socket's own stream: on Windows a `try_clone` does not share it.
    let tcp = match socket.get_mut() {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::Rustls(tls) => &mut tls.sock,
        _ => return lost("unsupported TLS stream", false),
    };
    if let Err(error) = tcp.set_read_timeout(Some(POLL)) {
        return lost(error, false);
    }
    let version = config.protocol.load(Ordering::Acquire).clamp(PROTOCOL_1, PROTOCOL_LATEST);
    let can_edit = shared.can_edit.load(Ordering::Acquire);
    let hello = protocol::hello(version, env!("CARGO_PKG_VERSION"), can_edit, &config.name, Some(&config.window));
    if let Err(error) = socket.send(Message::text(hello)) {
        return lost(error, false);
    }
    let greeting = Greeting { protocol: version, at: Instant::now() };
    // pi-core learns the tab in view from `state` alone, also after a reconnect.
    let active = shared.active.load(Ordering::Acquire);
    if version >= PROTOCOL_2
        && let Err(error) = socket.send(Message::text(protocol::state(version, can_edit, active, shared.view().as_ref())))
    {
        return lost(error, false);
    }
    shared.set_status(PicoreStatus::Connected { email_or_name: config.name.clone() });
    if to_app.send(ToApp::Connected).is_err() {
        return End::Stop;
    }
    wake();
    let mut pending = Pending::new();
    let end = match serve(&mut socket, &mut pending, config, greeting, to_app, from_app, wake) {
        Err(end) => end,
        Ok(never) => match never {},
    };
    // pi-core gave up on these with the connection: running one now could change the drawing
    // after the model was told the call failed, and its retry would apply it twice. One that
    // already started settles in the ledger when it ends.
    let now = Instant::now();
    for (id, (_, state, _)) in pending {
        give_up(&id, &state, &config.ledger, now);
    }
    end
}

/// Requests sent to the egui thread and not yet answered: id -> (reply deadline, state, when it arrived).
type Pending = HashMap<String, (Instant, Arc<AtomicU8>, Instant)>;

/// The hello this connection opened with.
#[derive(Clone, Copy)]
struct Greeting {
    protocol: u32,
    at: Instant,
}

fn send(socket: &mut Socket, sent: &mut Instant, message: Message) -> Result<(), End> {
    socket.send(message).map_err(|error| lost(error, true))?;
    *sent = Instant::now();
    Ok(())
}

fn serve(
    socket: &mut Socket,
    pending: &mut Pending,
    config: &Config,
    greeting: Greeting,
    to_app: &Sender<ToApp>,
    from_app: &Receiver<ToSocket>,
    wake: &(dyn Fn() + Send + Sync),
) -> Result<Infallible, End> {
    let (timing, ledger) = (&config.timing, config.ledger.as_ref());
    let (mut received, mut sent) = (Instant::now(), Instant::now());
    loop {
        loop {
            match from_app.try_recv() {
                Ok(ToSocket::Stop) | Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Err(End::Stop);
                }
                Ok(ToSocket::State { can_edit, active, view }) => {
                    send(socket, &mut sent, Message::text(protocol::state(greeting.protocol, can_edit, active, view.as_ref())))?;
                }
                // A reply after its timeout was already answered.
                Ok(ToSocket::Reply { id, reply, drawing, edited, revision, draft }) => {
                    if pending.remove(&id).is_some() {
                        let drawing = drawing.as_deref().filter(|_| greeting.protocol >= PROTOCOL_2);
                        let edited = edited.filter(|_| greeting.protocol >= PROTOCOL_5);
                        let revision = revision.filter(|_| greeting.protocol >= PROTOCOL_6 || (draft && greeting.protocol >= PROTOCOL_4));
                        send(socket, &mut sent, Message::text(protocol::res(&id, &reply, drawing, edited, revision)))?;
                    }
                }
                Ok(ToSocket::Replayed { id, recorded }) => {
                    if pending.remove(&id).is_some() {
                        send(socket, &mut sent, Message::text(protocol::replayed(&id, &recorded)))?;
                    }
                }
                Ok(ToSocket::Frame(frame)) => {
                    if greeting.protocol >= PROTOCOL_4 {
                        send(socket, &mut sent, Message::text(frame))?;
                    }
                }
                // Only for a request still waiting: pi-core ignores any other.
                Ok(ToSocket::Progress { id, bytes, total }) => {
                    if let Some((deadline, _, arrived)) = pending.get_mut(&id) {
                        *deadline = (*arrived + timing.transfer + TRANSFER_GRACE).max(*deadline);
                        send(socket, &mut sent, Message::text(protocol::progress(&id, bytes, total)))?;
                    }
                }
                // An older pi-core refuses frames it does not know.
                Ok(ToSocket::Discarded(discard)) => {
                    if greeting.protocol >= PROTOCOL_4 {
                        send(socket, &mut sent, Message::text(protocol::discarded(&discard)))?;
                    }
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        let now = Instant::now();
        let expired: Vec<String> = pending.iter().filter(|(_, (deadline, ..))| *deadline <= now).map(|(id, _)| id.clone()).collect();
        for id in expired {
            if let Some((_, state, _)) = pending.remove(&id) {
                give_up(&id, &state, ledger, now);
                let timeout = Reply::refused(ErrorCode::Timeout, protocol::TIMEOUT_MESSAGE);
                send(socket, &mut sent, Message::text(protocol::res(&id, &timeout, None, None, None)))?;
            }
        }
        if now.duration_since(received) >= timing.idle {
            return Err(lost("no answer from pi-core", true));
        }
        if now.duration_since(sent) >= timing.ping {
            send(socket, &mut sent, Message::Ping(Default::default()))?;
        }
        let frame = match socket.read() {
            Ok(frame) => frame,
            Err(Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(Error::Capacity(error)) => {
                let _ = socket.close(Some(CloseFrame { code: CloseCode::Size, reason: Utf8Bytes::from_static("message too big") }));
                let _ = socket.flush();
                return Err(lost(error, true));
            }
            Err(error) => return Err(lost(error, true)),
        };
        received = Instant::now();
        match frame {
            Message::Text(text) => match protocol::parse(text.as_str()) {
                ServerFrame::Request(request) if !pending.contains_key(&request.id) => {
                    // Received on an earlier connection: running it again could apply it twice.
                    if ledger.knows(&request.id) {
                        let duplicate = Reply::refused(ErrorCode::BadRequest, protocol::DUPLICATE_MESSAGE);
                        send(socket, &mut sent, Message::text(protocol::res(&request.id, &duplicate, None, None, None)))?;
                        continue;
                    }
                    if pending.len() >= MAX_PENDING {
                        ledger.settle(&request.id, Outcome::Refused, now);
                        let busy = Reply::refused(ErrorCode::Busy, protocol::TOO_MANY_MESSAGE);
                        send(socket, &mut sent, Message::text(protocol::res(&request.id, &busy, None, None, None)))?;
                        continue;
                    }
                    ledger.received(&request.id, now);
                    let state = Arc::new(AtomicU8::new(QUEUED));
                    pending.insert(request.id.clone(), (now + timing.reply, state.clone(), now));
                    if to_app.send(ToApp::Job(Box::new(Job { request, protocol: greeting.protocol, arrived: now, state }))).is_err() {
                        return Err(End::Stop);
                    }
                    wake();
                }
                ServerFrame::BadRequest { id, message } => {
                    send(socket, &mut sent, Message::text(protocol::res(&id, &Reply::refused(ErrorCode::BadRequest, message), None, None, None)))?;
                }
                ServerFrame::Receipt { id, of } => {
                    send(socket, &mut sent, Message::text(protocol::receipt_res(&id, &of, ledger.outcome(&of))))?;
                }
                ServerFrame::Bye { replaced } => return Err(if replaced { End::Replaced } else { End::Revoked }),
                ServerFrame::TurnEnd { session, status, draft } => {
                    if to_app.send(ToApp::TurnEnd { session, status, draft: draft && greeting.protocol >= PROTOCOL_4 }).is_err() {
                        return Err(End::Stop);
                    }
                    wake();
                }
                ServerFrame::DraftDecide { id, turn, model, decision, preview_hash } => {
                    if greeting.protocol >= PROTOCOL_4 {
                        if to_app.send(ToApp::DraftDecide { id, turn, model, decision, preview_hash }).is_err() {
                            return Err(End::Stop);
                        }
                        wake();
                    }
                }
                ServerFrame::Request(_) | ServerFrame::Ignored => {}
            },
            Message::Close(frame) => {
                let downgrade = greeting.protocol > PROTOCOL_1 && greeting.at.elapsed() < DOWNGRADE_WINDOW;
                return Err(match frame {
                    Some(frame) if u16::from(frame.code) == CLOSE_REVOKED => End::Revoked,
                    Some(frame) if u16::from(frame.code) == CLOSE_POLICY && downgrade => {
                        End::Downgrade { to: greeting.protocol.saturating_sub(1).max(PROTOCOL_1) }
                    }
                    Some(frame) => lost(format!("pi-core closed the connection ({})", u16::from(frame.code)), true),
                    None => lost("pi-core closed the connection", true),
                });
            }
            _ => {}
        }
    }
}

/// This computer's name for the device list in pi-core.
pub fn computer_name() -> String {
    let from_env = |key: &str| std::env::var(key).ok().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
    let name = from_env("COMPUTERNAME")
        .or_else(|| from_env("HOSTNAME"))
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()))
        .unwrap_or_else(|| "UbotCAD".to_owned());
    name.chars().take(64).collect()
}

#[cfg(test)]
mod tests;
