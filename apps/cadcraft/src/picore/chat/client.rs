//! The chat socket, on its own thread: pi-core's `/ws` with the device token as its bearer and no
//! `Origin` (pi-core refuses a bearer that comes with one). Frames go out as the UI thread queues
//! them and come back parsed. Reconnects with backoff until stopped, revoked or refused.

use std::convert::Infallible;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, HandshakeError, Message, Utf8Bytes, WebSocket};

use super::frames::{self, Incoming};
use crate::picore::socket::{MAX_MESSAGE_BYTES, ws_url};

/// pi-core closes the socket with this code when the device or the account is revoked.
const CLOSE_REVOKED: u16 = 4401;
const DEVICE_PATH: &str = "/api/cad-device/ws";
/// How long a read waits before the thread looks at frames to send.
const POLL: Duration = Duration::from_millis(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub backoff_start: Duration,
    pub backoff_max: Duration,
    /// No frame for this long means the connection is dead: a dropped network sends nothing to read.
    pub idle: Duration,
    /// Nothing sent for this long sends a ping, which also draws the gateway's answer.
    pub ping: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            backoff_start: Duration::from_secs(1),
            backoff_max: Duration::from_secs(30),
            idle: Duration::from_secs(75),
            ping: Duration::from_secs(30),
        }
    }
}

pub enum ToClient {
    Send(String),
    Stop,
}

pub enum FromClient {
    Online,
    Lost,
    /// The device or the account was revoked: the thread has ended.
    Revoked,
    /// pi-core refused the device token on `/ws`: it predates chat in UbotCAD, or has live drawing off. The thread has ended.
    Unsupported,
    Frame(Incoming),
}

pub struct Config {
    pub url: String,
    pub token: String,
    pub timing: Timing,
}

/// The chat socket's URL for a pi-core address, under the device socket's rules; `window` lets
/// pi-core bind this panel's chats to this window.
pub fn chat_url(server: &str, window: &str) -> Result<String, String> {
    let device = ws_url(server)?;
    device.strip_suffix(DEVICE_PATH).map(|base| format!("{base}/ws?window={window}")).ok_or_else(|| format!("Not a pi-core address: {server}"))
}

/// Starts the socket thread; it runs until `Stop`, until `from_app` is dropped, or until refused.
pub fn start(config: Config, to_app: Sender<FromClient>, from_app: Receiver<ToClient>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("picore-chat".into())
        .spawn(move || run(&config, &to_app, &from_app, wake.as_ref()))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

enum End {
    Stop,
    Revoked,
    Unsupported,
    Lost { reason: String, greeted: bool },
}

fn lost(reason: impl std::fmt::Display, greeted: bool) -> End {
    End::Lost { reason: reason.to_string(), greeted }
}

fn run(config: &Config, to_app: &Sender<FromClient>, from_app: &Receiver<ToClient>, wake: &(dyn Fn() + Send + Sync)) {
    let mut backoff = config.timing.backoff_start;
    loop {
        let tell = |message: FromClient| {
            let _ = to_app.send(message);
            wake();
        };
        match connection(config, to_app, from_app, wake) {
            End::Stop => return,
            End::Revoked => return tell(FromClient::Revoked),
            End::Unsupported => return tell(FromClient::Unsupported),
            End::Lost { reason, greeted } => {
                log::warn!("pi-core chat: {reason}");
                tell(FromClient::Lost);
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

/// Waits `delay` for a `Stop`; frames queued meanwhile belong to the lost connection and are dropped.
fn stopped_while_waiting(from_app: &Receiver<ToClient>, delay: Duration) -> bool {
    let until = Instant::now() + delay;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match from_app.recv_timeout(left) {
            Ok(ToClient::Stop) | Err(RecvTimeoutError::Disconnected) => return true,
            Ok(ToClient::Send(_)) => {}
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

fn connection(config: &Config, to_app: &Sender<FromClient>, from_app: &Receiver<ToClient>, wake: &(dyn Fn() + Send + Sync)) -> End {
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
        // The device socket reports a revoked token; here a refusal means the server cannot chat.
        Err(HandshakeError::Failure(Error::Http(response))) if response.status() == 401 => return End::Unsupported,
        Err(error) => return lost(error, false),
    };
    // Set on the socket's own stream: on Windows a `try_clone` does not share it.
    let tcp = match socket.get_mut() {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::Rustls(tls) => &mut tls.sock,
        _ => return lost("unsupported TLS stream", false),
    };
    if let Err(error) = tcp.set_read_timeout(Some(POLL)) {
        return lost(error, false);
    }
    // Queued for a lost connection: the store asks again once it hears this one is up.
    loop {
        match from_app.try_recv() {
            Ok(ToClient::Send(_)) => {}
            Ok(ToClient::Stop) | Err(TryRecvError::Disconnected) => return End::Stop,
            Err(TryRecvError::Empty) => break,
        }
    }
    if to_app.send(FromClient::Online).is_err() {
        return End::Stop;
    }
    wake();
    match serve(&mut socket, &config.timing, to_app, from_app, wake) {
        Err(end) => end,
        Ok(never) => match never {},
    }
}

fn send(socket: &mut Socket, sent: &mut Instant, message: Message) -> Result<(), End> {
    socket.send(message).map_err(|error| lost(error, true))?;
    *sent = Instant::now();
    Ok(())
}

fn serve(
    socket: &mut Socket,
    timing: &Timing,
    to_app: &Sender<FromClient>,
    from_app: &Receiver<ToClient>,
    wake: &(dyn Fn() + Send + Sync),
) -> Result<Infallible, End> {
    let (mut received, mut sent) = (Instant::now(), Instant::now());
    loop {
        loop {
            match from_app.try_recv() {
                Ok(ToClient::Stop) | Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Err(End::Stop);
                }
                Ok(ToClient::Send(text)) => send(socket, &mut sent, Message::text(text))?,
                Err(TryRecvError::Empty) => break,
            }
        }
        let now = Instant::now();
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
            Message::Text(text) => {
                if to_app.send(FromClient::Frame(frames::parse(text.as_str()))).is_err() {
                    return Err(End::Stop);
                }
                wake();
            }
            Message::Close(frame) => {
                return Err(match frame {
                    Some(frame) if u16::from(frame.code) == CLOSE_REVOKED => End::Revoked,
                    Some(frame) => lost(format!("pi-core closed the chat connection ({})", u16::from(frame.code)), true),
                    None => lost("pi-core closed the chat connection", true),
                });
            }
            _ => {}
        }
    }
}
