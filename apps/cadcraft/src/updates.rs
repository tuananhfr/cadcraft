//! Windows update notices. Only the public company feed is read; drawings and PI tokens are never sent.
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cadcraft_ui_egui::updates::{Download, Release, Status, UpdateHost};

use crate::self_update;
use serde_json::Value;

const FEED: &str = "https://ubotbuild.com/downloads/ubotcad/latest.signed.json";
const PERIOD: Duration = Duration::from_secs(4 * 60 * 60);
const MAX_MANIFEST: u64 = 64 * 1024;

pub struct DesktopUpdates {
    ctx: egui::Context,
    status: RefCell<Status>,
    pending: RefCell<Option<Receiver<Status>>>,
    checked: Cell<Instant>,
    /// The installed cadcraft.exe when this is the MSI install (found on the first check); a portable copy only links to the installer.
    installed: Arc<OnceLock<Option<PathBuf>>>,
    download: Arc<Mutex<Download>>,
    /// The installer being downloaded, or downloaded and checked.
    installer: RefCell<Option<PathBuf>>,
    install: Cell<bool>,
}

impl DesktopUpdates {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            ctx,
            status: RefCell::new(Status::Idle),
            pending: RefCell::new(None),
            checked: Cell::new(Instant::now()),
            installed: Arc::new(OnceLock::new()),
            download: Arc::new(Mutex::new(Download::Idle)),
            installer: RefCell::new(None),
            install: Cell::new(false),
        }
    }

    fn set_download(&self, state: Download) {
        if let Ok(mut d) = self.download.lock() {
            *d = state;
        }
    }
}

impl UpdateHost for DesktopUpdates {
    fn status(&self) -> Status {
        let received = self.pending.borrow().as_ref().map(Receiver::try_recv);
        match received {
            Some(Ok(status)) => {
                *self.status.borrow_mut() = status;
                self.pending.borrow_mut().take();
            }
            Some(Err(TryRecvError::Disconnected)) => {
                *self.status.borrow_mut() = Status::Failed;
                self.pending.borrow_mut().take();
            }
            _ => {}
        }
        if self.checked.get().elapsed() >= PERIOD {
            self.check();
        }
        self.ctx.request_repaint_after(PERIOD.saturating_sub(self.checked.get().elapsed()));
        self.status.borrow().clone()
    }

    fn check(&self) {
        if *self.status.borrow() == Status::Checking {
            return;
        }
        self.checked.set(Instant::now());
        *self.status.borrow_mut() = Status::Checking;
        let (tx, rx) = mpsc::channel();
        *self.pending.borrow_mut() = Some(rx);
        let ctx = self.ctx.clone();
        let installed = Arc::clone(&self.installed);
        if std::thread::Builder::new()
            .name("ubotcad-updates".into())
            .spawn(move || {
                installed.get_or_init(|| {
                    // Once per run, before anything is downloaded: earlier updates' leftovers go.
                    self_update::clean_up(None);
                    self_update::installed_exe()
                });
                let _ = tx.send(fetch(FEED, env!("CARGO_PKG_VERSION")).unwrap_or(Status::Failed));
                ctx.request_repaint();
            })
            .is_err()
        {
            self.pending.borrow_mut().take();
            *self.status.borrow_mut() = Status::Failed;
        }
        self.ctx.request_repaint();
    }

    fn can_install(&self) -> bool {
        self.installed.get().is_some_and(Option::is_some)
    }

    fn download(&self, release: &Release) {
        if !self.can_install() || matches!(self.download_state(), Download::Downloading { .. }) {
            return;
        }
        let dest = self_update::installer_path(&release.version);
        *self.installer.borrow_mut() = Some(dest.clone());
        self.set_download(Download::Downloading { received: 0, total: release.size });
        let (state, ctx, release) = (Arc::clone(&self.download), self.ctx.clone(), release.clone());
        let spawned = std::thread::Builder::new().name("ubotcad-update-download".into()).spawn(move || {
            let set = |d: Download| {
                if let Ok(mut s) = state.lock() {
                    *s = d;
                }
                ctx.request_repaint();
            };
            self_update::clean_up(Some(&dest));
            let progress = |received| set(Download::Downloading { received, total: release.size });
            let result = self_update::download(&release.url, &release.sha256, release.size, &dest, &progress);
            set(match result {
                Ok(()) => Download::Ready,
                Err(code) => {
                    log::warn!("update download failed: {code}");
                    Download::Failed(code)
                }
            });
        });
        if spawned.is_err() {
            self.set_download(Download::Failed("thread".into()));
        }
    }

    fn download_state(&self) -> Download {
        self.download.lock().map(|d| d.clone()).unwrap_or(Download::Failed("state".into()))
    }

    fn install_on_exit(&self) {
        self.install.set(self.download_state() == Download::Ready);
    }

    fn on_exit(&self) {
        if !self.install.get() {
            return;
        }
        let (Some(msi), Some(Some(installed))) = (self.installer.borrow().clone(), self.installed.get().cloned()) else { return };
        match self_update::hand_over(&msi, &installed) {
            Ok(()) => log::info!("installing update {} after exit", msi.display()),
            Err(e) => log::warn!("could not hand over to the update installer: {e}"),
        }
    }
}

fn fetch(url: &str, current: &str) -> Result<Status, ()> {
    let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = match agent.get(url).header("Cache-Control", "no-cache").call() {
        Err(ureq::Error::StatusCode(404)) => return Err(()),
        result => result.map_err(|_| ())?,
    };
    let text = response.body_mut().with_config().limit(MAX_MANIFEST).read_to_string().map_err(|_| ())?;
    let payload = crate::update_signature::verify(&text).map_err(|_| ())?;
    parse(&payload, current)
}

fn version(text: &str) -> Option<(u64, u64, u64)> {
    if text.len() > 64 {
        return None;
    }
    let mut parts = text.split('.');
    let number = |part: &str| {
        if part.is_empty() || (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    let result = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
    parts.next().is_none().then_some(result)
}

fn parse(text: &str, current: &str) -> Result<Status, ()> {
    if text.len() as u64 > MAX_MANIFEST {
        return Err(());
    }
    let value: Value = serde_json::from_str(text).map_err(|_| ())?;
    if value.get("product").and_then(Value::as_str) != Some("ubotcad") {
        return Err(());
    }
    if value.get("available").and_then(Value::as_bool) == Some(false) {
        return Ok(Status::Unpublished);
    }
    if value.get("draft").and_then(Value::as_bool) != Some(false) || value.get("prerelease").and_then(Value::as_bool) != Some(false) {
        return Err(());
    }
    let tag = value.get("tag_name").and_then(Value::as_str).ok_or(())?;
    let next = tag.strip_prefix("ubotcad-v").ok_or(())?;
    let next_version = version(next).ok_or(())?;
    let current_base = current.split(['-', '+']).next().ok_or(())?;
    let current_version = version(current_base).ok_or(())?;
    let asset = value
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| assets.iter().find(|a| a.get("name").and_then(Value::as_str) == Some("UbotCAD-windows-x64.msi")))
        .ok_or(())?;
    let digest = asset.get("digest").and_then(Value::as_str).and_then(|s| s.strip_prefix("sha256:")).ok_or(())?;
    let size = asset.get("size").and_then(Value::as_u64).ok_or(())?;
    if asset.get("state").and_then(Value::as_str) != Some("uploaded")
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || !(1..=512 * 1024 * 1024).contains(&size)
    {
        return Err(());
    }
    if next_version < current_version || (next_version == current_version && !current.contains('-')) {
        return Ok(Status::Current);
    }
    Ok(Status::Available(Release {
        version: next.into(),
        // Never follow a manifest-supplied executable URL or a private GitLab redirect.
        url: format!("https://ubotbuild.com/downloads/ubotcad/{tag}/UbotCAD-windows-x64.msi"),
        notes: value.get("body").and_then(Value::as_str).unwrap_or_default().chars().take(10_000).collect(),
        sha256: digest.to_ascii_lowercase(),
        size,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructing_the_host_does_not_start_a_network_request() {
        let host = DesktopUpdates::new(egui::Context::default());
        assert_eq!(host.status(), Status::Idle);
        assert!(host.pending.borrow().is_none());
    }

    #[test]
    fn http_feed_handles_unpublished_and_oversized_responses() {
        use std::io::{Read, Write};
        for (status, body, expected) in [
            ("404 Not Found", String::new(), Err(())),
            ("200 OK", "x".repeat(70_000), Err(())),
            ("200 OK", r#"{"product":"ubotcad","available":false}"#.to_string(), Err(())),
            ("200 OK", include_str!("../tests/fixtures/update-signed.json").to_string(), Ok(Status::Current)),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/latest.json", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let _ = stream.read(&mut [0; 4096]);
                let header = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            });
            assert_eq!(fetch(&url, "0.10.2"), expected);
            server.join().unwrap();
        }
    }
    use serde_json::json;

    fn feed(tag: &str) -> Value {
        json!({"product":"ubotcad", "tag_name":tag, "draft":false, "prerelease":false,
            "assets":[{"name":"UbotCAD-windows-x64.msi", "state":"uploaded", "size":100, "digest":format!("sha256:{}", "a".repeat(64)), "browser_download_url":"https://evil.example/update.exe"}]})
    }

    #[test]
    fn compares_numeric_versions_and_never_downgrades() {
        for (current, tag, newer) in [
            ("0.9.9", "ubotcad-v0.10.0", true),
            ("0.10.0", "ubotcad-v0.10.0", false),
            ("0.11.0", "ubotcad-v0.10.9", false),
            ("0.10.0-rc.1", "ubotcad-v0.10.0", true),
        ] {
            assert_eq!(matches!(parse(&feed(tag).to_string(), current).unwrap(), Status::Available(_)), newer);
        }
    }

    #[test]
    fn download_url_is_derived_from_a_validated_tag() {
        let Status::Available(release) = parse(&feed("ubotcad-v0.11.0").to_string(), "0.10.0").unwrap() else { panic!("missing update") };
        assert_eq!(release.url, "https://ubotbuild.com/downloads/ubotcad/ubotcad-v0.11.0/UbotCAD-windows-x64.msi");
    }

    #[test]
    fn rejects_wrong_products_prereleases_paths_and_missing_assets() {
        for tag in ["v0.11.0", "ubotcad-v../bad", "ubotcad-v01.2.3", "ubotcad-v0.11.0-rc.1", "ubotcad-v999999999999999999999.0.0"] {
            assert!(parse(&feed(tag).to_string(), "0.10.0").is_err());
        }
        for (key, bad) in [("product", json!("ubotbim")), ("draft", json!(true)), ("prerelease", json!(true)), ("assets", json!([]))] {
            let mut value = feed("ubotcad-v0.11.0");
            value[key] = bad;
            assert!(parse(&value.to_string(), "0.10.0").is_err());
        }
    }

    #[test]
    fn requires_a_checksum_and_a_complete_bounded_installer() {
        for patch in [json!({"digest":""}), json!({"size":0}), json!({"size":0.5}), json!({"size":1024_u64*1024*1024}), json!({"state":"pending"})] {
            let mut value = feed("ubotcad-v0.11.0");
            for (k, v) in patch.as_object().unwrap() {
                value["assets"][0][k] = v.clone();
            }
            assert!(parse(&value.to_string(), "0.10.0").is_err());
        }
        assert_eq!(parse(r#"{"product":"ubotcad","available":false}"#, "0.10.0"), Ok(Status::Unpublished));
        assert!(parse(&"x".repeat(70_000), "0.10.0").is_err());
    }
}
