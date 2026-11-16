//! One UbotCAD window for files opened from the file manager (góp ý 16/11 mục 11): double-clicking
//! a drawing while UbotCAD runs hands the file to the running window, which opens it as a tab (or
//! brings its tab to the front when it is open already), instead of starting a second, independent
//! copy of the app whose edits would overwrite the first's.
//!
//! The running app listens on a loopback port and writes the port and a random key to
//! `<settings dir>/instance`. A new start with files reads it, sends the key and the paths, and exits
//! when the running app acknowledges them. Anything that fails (no file, nobody listening, a wrong
//! key, a slow answer) just starts the app as before.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// The file in the settings folder naming the running app's port and key.
pub const FILE: &str = "instance";
/// The most one hand-over carries (paths of files dropped together), and the longest path.
const MAX_FILES: usize = 256;
const MAX_LINE: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_millis(1500);
const ACK: &str = "ok";

/// The files other starts of the app handed over, read on the UI thread.
pub struct Inbox {
    rx: Receiver<Vec<String>>,
}

impl Inbox {
    /// The paths handed over since the last call.
    pub fn take(&self) -> Vec<String> {
        self.rx.try_iter().flatten().collect()
    }
}

fn key() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u32 {
        let mut h = RandomState::new().build_hasher();
        h.write_u32(i);
        h.write_u32(std::process::id());
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// The port and key in `file`'s text ("port key").
fn parse(text: &str) -> Option<(u16, String)> {
    let mut parts = text.split_whitespace();
    let port = parts.next()?.parse::<u16>().ok().filter(|p| *p != 0)?;
    let key = parts.next()?.to_string();
    (key.len() >= 16 && key.len() <= 128).then_some((port, key))
}

/// Hand `files` to the app already running from `dir`. True when it took them (this start then
/// has nothing more to do).
pub fn forward(dir: &Path, files: &[String]) -> bool {
    if files.is_empty() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else { return false };
    let Some((port, key)) = parse(&text) else { return false };
    send(port, &key, files).unwrap_or(false)
}

fn send(port: u16, key: &str, files: &[String]) -> std::io::Result<bool> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let absolute: Vec<String> = files
        .iter()
        .take(MAX_FILES)
        .map(|f| std::path::absolute(f).map_or_else(|_| f.clone(), |p| p.to_string_lossy().into_owned()))
        .filter(|f| !f.contains('\n') && !f.contains('\r'))
        .collect();
    let mut msg = format!("{key}\n");
    for f in &absolute {
        msg.push_str(f);
        msg.push('\n');
    }
    msg.push('\n');
    stream.write_all(msg.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream.take(16)).read_line(&mut answer)?;
    Ok(answer.trim() == ACK)
}

/// Listen for files from later starts, and name this app in `dir` as the one to hand them to.
/// None when there is no settings folder or no port (the app then works as before).
pub fn listen(dir: &Path, ctx: egui::Context) -> Option<Inbox> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let key = key();
    let file: PathBuf = dir.join(FILE);
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&file, format!("{port} {key}\n")).ok()?;
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("cadcraft-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if serve(stream, &key, &tx).unwrap_or(false) {
                    ctx.request_repaint();
                }
            }
        })
        .ok()?;
    Some(Inbox { rx })
}

fn serve(stream: TcpStream, key: &str, tx: &Sender<Vec<String>>) -> std::io::Result<bool> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream.take(MAX_LINE * (MAX_FILES as u64 + 2)));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.trim_end() != key {
        return Ok(false);
    }
    let mut files = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let f = line.trim_end_matches(['\r', '\n']);
        if f.is_empty() {
            break;
        }
        if files.len() < MAX_FILES && f.len() as u64 <= MAX_LINE {
            files.push(f.to_string());
        }
    }
    writer.write_all(format!("{ACK}\n").as_bytes())?;
    let any = !files.is_empty();
    let _ = tx.send(files);
    Ok(any)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cadcraft-instance-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn files_reach_the_running_app() {
        let d = dir("ok");
        let inbox = listen(&d, egui::Context::default()).unwrap();
        assert!(forward(&d, &["C:/ban ve/Nhà A.dwg".to_string(), "b.dxf".to_string()]));
        let mut got = Vec::new();
        for _ in 0..100 {
            got.extend(inbox.take());
            if got.len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.len(), 2);
        assert!(got[0].ends_with("Nhà A.dwg"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nobody_listening_or_a_wrong_key_starts_the_app() {
        let d = dir("none");
        assert!(!forward(&d, &["a.dwg".to_string()]), "no file");
        let _inbox = listen(&d, egui::Context::default()).unwrap();
        assert!(!forward(&d, &[]), "nothing to hand over");
        let text = std::fs::read_to_string(d.join(FILE)).unwrap();
        let (port, _) = parse(&text).unwrap();
        std::fs::write(d.join(FILE), format!("{port} {}\n", "0".repeat(32))).unwrap();
        assert!(!forward(&d, &["a.dwg".to_string()]), "wrong key");
        std::fs::write(d.join(FILE), "garbage").unwrap();
        assert!(!forward(&d, &["a.dwg".to_string()]));
        let _ = std::fs::remove_dir_all(&d);
    }
}
