//! Installing an update from inside the app (Windows MSI installs only).
//!
//! The installer of a release is downloaded into `%TEMP%\UbotCAD-update` and kept only if its size and
//! SHA-256 match the signed release metadata. Windows Installer cannot replace `UbotCAD.exe` while it
//! runs, so on exit the app hands over to a copy of itself (`--finish-update`): the copy waits until the
//! app is gone (its end of a pipe closes), runs the installer with a progress bar and no questions
//! (`msiexec /passive`), and opens UbotCAD again, saying whether the update went in.
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use sha2::{Digest, Sha256};

/// Exit codes of a successful Windows Installer run: done, done but a restart is needed, restart started.
const MSI_OK: [i32; 3] = [0, 3010, 1641];
pub const FINISH_ARG: &str = "--finish-update";
pub const UPDATED_ARG: &str = "--updated";
pub const FAILED_ARG: &str = "--update-failed";
/// The program the MSI installs (Cargo builds it as cadcraft.exe; packaging renames it).
pub const APP_EXE: &str = "UbotCAD.exe";

pub fn update_dir() -> PathBuf {
    std::env::temp_dir().join("UbotCAD-update")
}

/// Where a release's installer is downloaded to.
pub fn installer_path(version: &str) -> PathBuf {
    update_dir().join(format!("UbotCAD-{version}.msi"))
}

/// The installed [`APP_EXE`] when this program is it: the folder the MSI recorded is the one this
/// program runs from. A portable copy (the ZIP) is not updated in place.
pub fn installed_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = registered_install_folder()?;
    let installed = Path::new(&folder).join(APP_EXE);
    same_file(&exe, &installed).then_some(installed)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

fn system32(program: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(program), |root| Path::new(&root).join("System32").join(program))
}

/// `InstallFolder` under HKLM\Software\UbotBuild\UbotCAD, which the MSI writes (cadcraft.wxs).
fn registered_install_folder() -> Option<String> {
    let mut command = Command::new(system32("reg.exe"));
    command.args(["query", r"HKLM\Software\UbotBuild\UbotCAD", "/v", "InstallFolder"]).stdin(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut command);
    let output = command.output().ok()?;
    output.status.success().then(|| parse_reg_value(&String::from_utf8_lossy(&output.stdout), "InstallFolder")).flatten()
}

/// The value of `name` in `reg query` output: `    InstallFolder    REG_SZ    C:\Program Files\UbotCAD\`.
fn parse_reg_value(output: &str, name: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix(name)?;
        let value = rest.trim_start().strip_prefix("REG_SZ")?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

#[cfg(windows)]
fn hide_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_command: &mut Command) {}

/// Removes the leftovers of earlier updates: installers of other versions and copies of the updater.
pub fn clean_up(keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(update_dir()) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if Some(path.as_path()) != keep {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn sha256_of(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads `url` to `dest`, keeping it only with exactly `size` bytes and the SHA-256 `sha256`. An
/// installer already there and complete is not downloaded again. `progress` is told the bytes received.
/// The error is a short code shown to the user: `net`, `http-<status>`, `disk`, `size` or `checksum`.
pub fn download(url: &str, sha256: &str, size: u64, dest: &Path, progress: &dyn Fn(u64)) -> Result<(), String> {
    if dest.metadata().is_ok_and(|m| m.len() == size) && sha256_of(dest).is_ok_and(|h| h.eq_ignore_ascii_case(sha256)) {
        progress(size);
        return Ok(());
    }
    let disk = |_| "disk".to_string();
    std::fs::create_dir_all(dest.parent().unwrap_or(Path::new("."))).map_err(disk)?;
    let config =
        ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_body(Some(Duration::from_secs(60))).build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = match agent.get(url).call() {
        Err(ureq::Error::StatusCode(status)) => return Err(format!("http-{status}")),
        result => result.map_err(|_| "net".to_string())?,
    };
    let part = dest.with_extension("msi.part");
    let mut file = File::create(&part).map_err(disk)?;
    let mut reader = response.body_mut().with_config().limit(size.saturating_add(1)).reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    let mut received = 0u64;
    let result = loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => n,
            Err(_) => break Err("net".to_string()),
        };
        received += n as u64;
        if received > size {
            break Err("size".to_string());
        }
        hasher.update(&buf[..n]);
        if file.write_all(&buf[..n]).is_err() {
            break Err("disk".to_string());
        }
        progress(received);
    };
    let result = result
        .and_then(|()| file.sync_all().map_err(disk))
        .and_then(|()| if received == size { Ok(()) } else { Err("size".to_string()) })
        .and_then(|()| if hex(&hasher.finalize()).eq_ignore_ascii_case(sha256) { Ok(()) } else { Err("checksum".to_string()) });
    drop(file);
    match result {
        Ok(()) => std::fs::rename(&part, dest).map_err(disk),
        Err(error) => {
            let _ = std::fs::remove_file(&part);
            Err(error)
        }
    }
}

/// Starts a copy of this program that installs `msi` once this process has exited and then opens
/// `installed` again. The caller exits right after.
pub fn hand_over(msi: &Path, installed: &Path) -> io::Result<()> {
    let copy = update_dir().join(format!("ubotcad-updater-{}.exe", std::process::id()));
    std::fs::copy(std::env::current_exe()?, &copy)?;
    let mut child = Command::new(&copy).arg(FINISH_ARG).arg(msi).arg(installed).stdin(Stdio::piped()).spawn()?;
    // Our end of the pipe closes when this process exits, however it exits: that is the copy's signal.
    std::mem::forget(child.stdin.take());
    Ok(())
}

/// The copy's part (`--finish-update MSI INSTALLED_EXE`): waits for the app to exit, installs, reopens.
pub fn finish(mut args: impl Iterator<Item = String>) {
    let (Some(msi), Some(installed)) = (args.next().map(PathBuf::from), args.next().map(PathBuf::from)) else { return };
    // Read to the end: the end comes when the app that started us has exited.
    let _ = io::copy(&mut io::stdin(), &mut io::sink());
    // Only an installer this app downloaded, for an installed UbotCAD.exe.
    let downloaded = msi.parent().is_some_and(|dir| same_file(dir, &update_dir()))
        && msi.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi"))
        && msi.is_file();
    if !downloaded || !installed.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_EXE)) {
        return;
    }
    let log = msi.with_extension("log");
    let code = Command::new(system32("msiexec.exe"))
        .arg("/i")
        .arg(&msi)
        .args(["/passive", "/norestart", "/l*v"])
        .arg(&log)
        .stdin(Stdio::null())
        .status()
        .ok()
        .and_then(|s| s.code());
    let mut reopen = Command::new(&installed);
    match code {
        Some(code) if MSI_OK.contains(&code) => {
            let _ = std::fs::remove_file(&msi);
            reopen.arg(UPDATED_ARG);
        }
        // msiexec could not start: report it like an installer failure.
        code => {
            reopen.arg(FAILED_ARG).arg(code.map_or_else(|| "start".to_string(), |c| c.to_string()));
        }
    }
    let _ = reopen.spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_install_folder_from_reg_query_output() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\Software\\UbotBuild\\UbotCAD\r\n    InstallFolder    REG_SZ    C:\\Program Files\\UbotCAD\\\r\n\r\n";
        assert_eq!(parse_reg_value(out, "InstallFolder").as_deref(), Some("C:\\Program Files\\UbotCAD\\"));
        assert_eq!(parse_reg_value("    DesktopShortcut    REG_SZ    1", "InstallFolder"), None);
        assert_eq!(parse_reg_value("    InstallFolder    REG_DWORD    0x1", "InstallFolder"), None);
    }

    fn serve(body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/UbotCAD-windows-x64.msi", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        });
        (url, server)
    }

    #[test]
    fn keeps_a_download_only_with_the_signed_size_and_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("UbotCAD-9.9.9.msi");
        let body = b"synthetic installer".to_vec();
        let good = hex(&Sha256::digest(&body));

        let (url, server) = serve(body.clone());
        assert_eq!(download(&url, &"0".repeat(64), body.len() as u64, &dest, &|_| {}), Err("checksum".into()));
        server.join().unwrap();
        assert!(!dest.exists() && !dest.with_extension("msi.part").exists(), "a bad download is not kept");

        let (url, server) = serve(body.clone());
        assert_eq!(download(&url, &good, body.len() as u64 - 1, &dest, &|_| {}), Err("size".into()));
        server.join().unwrap();

        let (url, server) = serve(body.clone());
        let seen = std::cell::Cell::new(0);
        assert_eq!(download(&url, &good, body.len() as u64, &dest, &|n| seen.set(n)), Ok(()));
        server.join().unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(seen.get(), body.len() as u64);

        // Already downloaded: no request (nothing listens at this address).
        assert_eq!(download("http://127.0.0.1:9/none.msi", &good, body.len() as u64, &dest, &|_| {}), Ok(()));
    }

    #[test]
    fn an_unreachable_server_is_a_network_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(download("http://127.0.0.1:9/none.msi", &"0".repeat(64), 10, &dir.path().join("x.msi"), &|_| {}), Err("net".into()));
    }
}
