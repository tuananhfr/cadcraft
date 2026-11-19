//! Installing an update from inside the app (Windows MSI installs only).
//!
//! The installer of a release is downloaded into `%TEMP%\UbotCAD-update` and kept only if its size and
//! SHA-256 match the signed release metadata. Windows Installer cannot replace `UbotCAD.exe` while it
//! runs, so on exit the app hands over to a copy of itself (`--finish-update`): the copy waits until the
//! app is gone (its end of a pipe closes), checks the installer's SHA-256 once more while holding it open,
//! runs Windows Installer with no interface of its own (`/qn`), started with administrator rights through
//! Windows' permission prompt, and shows how it goes in UbotCAD's update window (`update_window.rs`). Then
//! it opens UbotCAD again, saying whether the update went in. When no window can open, the copy does the
//! same behind Windows Installer's own progress bar (`msiexec /passive`), as before the update window.
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::update_progress::{Failure, LogProgress, Stage, decode, outcome};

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

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

pub(crate) fn system32(program: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(program), |root| Path::new(&root).join("System32").join(program))
}

/// `InstallFolder` under HKLM\Software\UbotBuild\UbotCAD, which the MSI writes (cadcraft.wxs).
pub(crate) fn registered_install_folder() -> Option<String> {
    let mut command = Command::new(system32("reg.exe"));
    command.args(["query", r"HKLM\Software\UbotBuild\UbotCAD", "/v", "InstallFolder"]).stdin(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut command);
    let output = command.output().ok()?;
    output.status.success().then(|| parse_reg_value(&String::from_utf8_lossy(&output.stdout), "InstallFolder")).flatten()
}

/// The value of `name` in `reg query` output: `    InstallFolder    REG_SZ    C:\Program Files\UbotCAD\`.
pub(crate) fn parse_reg_value(output: &str, name: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix(name)?;
        let value = rest.trim_start().strip_prefix("REG_SZ")?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

#[cfg(windows)]
pub(crate) fn hide_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn hide_window(_command: &mut Command) {}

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
    sha256_read(&mut File::open(path)?)
}

fn sha256_read(file: &mut dyn Read) -> io::Result<String> {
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

/// Starts a copy of this program that installs `msi` (whose SHA-256, from the signed release, is
/// `sha256`) once this process has exited and then opens `installed` again. The caller exits right after.
pub fn hand_over(msi: &Path, sha256: &str, installed: &Path) -> io::Result<()> {
    let copy = update_dir().join(format!("ubotcad-updater-{}.exe", std::process::id()));
    std::fs::copy(std::env::current_exe()?, &copy)?;
    let mut child = Command::new(&copy).args(finish_args(msi, sha256, installed)).stdin(Stdio::piped()).spawn()?;
    // Our end of the pipe closes when this process exits, however it exits: that is the copy's signal.
    std::mem::forget(child.stdin.take());
    Ok(())
}

/// The copy's arguments, which [`parse_finish`] reads back: `--finish-update MSI sha256:HEX INSTALLED_EXE`.
fn finish_args(msi: &Path, sha256: &str, installed: &Path) -> Vec<std::ffi::OsString> {
    vec![FINISH_ARG.into(), msi.into(), format!("sha256:{}", sha256.to_ascii_lowercase()).into(), installed.into()]
}

/// What the copy is told: the installer, the SHA-256 it was checked against, and the program to open again.
#[derive(Clone, Debug, PartialEq)]
pub struct Finish {
    pub msi: PathBuf,
    pub sha256: String,
    pub installed: PathBuf,
}

/// The copy's arguments after `--finish-update`, when they are what [`hand_over`] makes for an installer
/// this app downloaded and an installed `UbotCAD.exe`; none otherwise. Anyone can start the program with
/// these arguments, so nothing is shown, installed, opened or deleted for anything else.
pub fn parse_finish(args: impl Iterator<Item = String>) -> Option<Finish> {
    parse_finish_in(args, &update_dir())
}

fn parse_finish_in(mut args: impl Iterator<Item = String>, update_dir: &Path) -> Option<Finish> {
    let (msi, sha256, installed) = (PathBuf::from(args.next()?), args.next()?, PathBuf::from(args.next()?));
    if args.next().is_some() {
        return None;
    }
    let sha256 = sha256.strip_prefix("sha256:").filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?.to_ascii_lowercase();
    // Only an installer this app downloaded, for an installed UbotCAD.exe.
    let downloaded =
        msi.parent().is_some_and(|dir| same_file(dir, update_dir)) && msi.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi")) && msi.is_file();
    (downloaded && installed.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_EXE))).then_some(Finish { msi, sha256, installed })
}

/// Blocks until the app that handed over has exited: read to the end, which comes when it has.
pub fn wait_for_app(parent: &mut dyn Read) {
    let _ = io::copy(parent, &mut io::sink());
}

/// Where Windows Installer writes its log: beside the installer (`UbotCAD-<version>.log`).
pub fn log_path(finish: &Finish) -> PathBuf {
    finish.msi.with_extension("log")
}

/// What Windows Installer exits with when it can't open the package it's given (ERROR_INSTALL_PACKAGE_OPEN_FAILED).
const PACKAGE_UNOPENABLE: i32 = 1620;

/// Opens the installer for reading, and on Windows so that nothing else can write to it or replace it while it's open.
fn hold(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    // FILE_SHARE_READ: others may read it, as Windows Installer does, and nothing more.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1);
    options.open(path)
}

/// Installs `finish.msi` with `run` (Windows Installer, given the installer and its log, started one way
/// or another: its exit code, or why it did not run), telling `on` each stage. The file is held open while
/// it runs, after its SHA-256 is checked once more, so nothing can swap it between that check and Windows
/// Installer reading it (the time taken over the permission prompt included). Should Windows Installer
/// refuse a file held so (1620), the hold is let go, the file checked again and run without it. `Ok` once
/// the new version is in.
pub fn install_with(finish: &Finish, on: &dyn Fn(Stage), run: &mut dyn FnMut(&Path, &Path) -> Result<i32, Failure>) -> Result<(), Failure> {
    on(Stage::Checking);
    let mut held = hold(&finish.msi).map_err(|_| Failure::Invalid)?;
    if !sha256_read(&mut held).is_ok_and(|digest| digest.eq_ignore_ascii_case(&finish.sha256)) {
        return Err(Failure::Invalid);
    }
    let log = log_path(finish);
    let mut code = run(&finish.msi, &log)?;
    if code == PACKAGE_UNOPENABLE {
        drop(held);
        if !sha256_of(&finish.msi).is_ok_and(|digest| digest.eq_ignore_ascii_case(&finish.sha256)) {
            return Err(Failure::Invalid);
        }
        code = run(&finish.msi, &log)?;
    }
    outcome(code)?;
    on(Stage::Done);
    Ok(())
}

/// Opens the installed UbotCAD again and tells it how the update went (`--updated`, or `--update-failed
/// <code>`, which it shows in its status bar). The installer goes once it is in; after a failure it stays
/// until the next start of UbotCAD clears the update folder ([`clean_up`]).
pub fn report(finish: &Finish, result: &Result<(), Failure>) {
    let mut reopen = Command::new(&finish.installed);
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(&finish.msi);
            reopen.arg(UPDATED_ARG);
        }
        Err(failure) => {
            reopen.arg(FAILED_ARG).arg(failure.code());
        }
    }
    let _ = reopen.spawn();
}

/// Windows Installer with a progress bar of its own and no questions (`/passive`), as the copy ran it
/// before the update window: what the copy falls back to when no window can open.
pub fn run_passive(msi: &Path, log: &Path) -> Result<i32, Failure> {
    let status =
        Command::new(system32("msiexec.exe")).arg("/i").arg(msi).args(["/passive", "/norestart", "/l*v"]).arg(log).stdin(Stdio::null()).status();
    match status {
        Ok(status) => status.code().ok_or_else(|| Failure::NotStarted("no exit code".into())),
        Err(e) => Err(Failure::NotStarted(e.to_string())),
    }
}

/// The copy's whole part without a window: waits for the app to exit, installs behind Windows Installer's
/// own progress bar, and opens UbotCAD again.
pub fn finish_passive(finish: &Finish) {
    wait_for_app(&mut io::stdin());
    let result = install_with(finish, &|_| {}, &mut run_passive);
    report(finish, &result);
}

/// How often the log is read and the window told while Windows Installer runs.
const POLL: Duration = Duration::from_millis(150);

/// The parameters Windows Installer is started with by [`run_elevated`]: install `msi`, no interface, no
/// restart, a verbose log flushed line by line (so the window can follow it).
pub fn elevated_parameters(msi: &Path, log: &Path) -> String {
    format!("/i {} /qn /norestart /l*v! {}", ubot_elevate::quoted(msi), ubot_elevate::quoted(log))
}

/// Windows Installer (by its full path) with no interface of its own, started with administrator rights
/// through Windows' permission prompt, which names Windows Installer; `on` is told the stage, with a
/// percentage read from its log as it grows.
pub fn run_elevated(msi: &Path, log: &Path, on: &dyn Fn(Stage)) -> Result<i32, Failure> {
    run_msiexec_elevated(&elevated_parameters(msi, log), log, LogProgress::default(), on)
}

/// Windows Installer started with `parameters` (which name `log` as its verbose log) as [`run_elevated`] starts it: `on` is told
/// [`Stage::Permission`] while Windows asks, then [`Stage::Installing`] with `progress` read from the log as it grows. Its exit
/// code once it has ended; [`Failure::Declined`] when the prompt is answered No, [`Failure::NotStarted`] when it cannot start.
/// The uninstall window runs `msiexec /x` this way too.
pub fn run_msiexec_elevated(parameters: &str, log: &Path, mut progress: LogProgress, on: &dyn Fn(Stage)) -> Result<i32, Failure> {
    let _ = std::fs::remove_file(log);
    on(Stage::Permission);
    // Asked through UbotCAD's own program (a copy named UbotCAD.exe), so the prompt shows UbotCAD and its logo.
    let process = ubot_elevate::spawn_installer(&system32("msiexec.exe"), "UbotCAD", parameters).map_err(|e| match e.raw_os_error() {
        Some(ubot_elevate::DECLINED) => Failure::Declined,
        _ => Failure::NotStarted(e.to_string()),
    })?;
    let mut reader = LogReader::default();
    let mut last = Instant::now();
    on(progress.stage());
    loop {
        let ended = process.wait(POLL).map_err(|e| Failure::NotStarted(e.to_string()))?;
        if let Some(text) = reader.read(log) {
            progress.feed(&text);
        }
        progress.tick(last.elapsed());
        last = Instant::now();
        on(progress.stage());
        if let Some(code) = ended {
            return Ok(code);
        }
    }
}

/// Reads what Windows Installer added to its log since the last read.
#[derive(Default)]
pub struct LogReader {
    offset: u64,
    utf16: Option<bool>,
}

impl LogReader {
    pub fn read(&mut self, log: &Path) -> Option<String> {
        let mut file = File::open(log).ok()?;
        let len = file.metadata().ok()?.len();
        if len < self.offset {
            self.offset = 0;
        }
        file.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut bytes = Vec::new();
        file.take(1 << 20).read_to_end(&mut bytes).ok()?;
        if bytes.is_empty() {
            return None;
        }
        let utf16 = *self.utf16.get_or_insert_with(|| bytes.starts_with(&[0xFF, 0xFE]));
        if utf16 && bytes.len() % 2 == 1 {
            bytes.pop();
        }
        self.offset += bytes.len() as u64;
        Some(decode(&bytes, utf16))
    }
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

    /// An update folder with a synthetic installer in it: the folder, the installer and its SHA-256.
    fn downloaded() -> (tempfile::TempDir, PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let msi = dir.path().join("UbotCAD-9.9.9.msi");
        std::fs::write(&msi, b"synthetic installer").unwrap();
        let digest = hex(&Sha256::digest(b"synthetic installer"));
        (dir, msi, digest)
    }

    fn strings(args: Vec<std::ffi::OsString>) -> Vec<String> {
        args.into_iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_copy_reads_back_what_the_app_hands_over() {
        let (dir, msi, digest) = downloaded();
        let installed = Path::new(r"C:\Program Files\UbotCAD\UbotCAD.exe");
        let args = strings(finish_args(&msi, &digest.to_ascii_uppercase(), installed));
        assert_eq!(args[0], FINISH_ARG);
        let finish = parse_finish_in(args.into_iter().skip(1), dir.path()).unwrap();
        assert_eq!(finish, Finish { msi: msi.clone(), sha256: digest.clone(), installed: installed.to_path_buf() });
    }

    #[test]
    fn the_copy_does_nothing_for_arguments_an_update_does_not_make() {
        let (dir, msi, digest) = downloaded();
        let other = tempfile::tempdir().unwrap();
        let installed = Path::new(r"C:\Program Files\UbotCAD\UbotCAD.exe");
        let parse = |args: Vec<String>| parse_finish_in(args.into_iter(), dir.path());
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let sha = format!("sha256:{digest}");
        assert!(parse(vec![s(&msi), sha.clone(), s(installed)]).is_some());
        // Another folder than the update folder.
        let elsewhere = other.path().join("UbotCAD-9.9.9.msi");
        std::fs::copy(&msi, &elsewhere).unwrap();
        assert!(parse(vec![s(&elsewhere), sha.clone(), s(installed)]).is_none());
        // Not an installer, or not there.
        let text = dir.path().join("UbotCAD-9.9.9.txt");
        std::fs::copy(&msi, &text).unwrap();
        assert!(parse(vec![s(&text), sha.clone(), s(installed)]).is_none());
        assert!(parse(vec![s(&dir.path().join("UbotCAD-1.0.0.msi")), sha.clone(), s(installed)]).is_none());
        // A digest that is not one.
        assert!(parse(vec![s(&msi), digest.clone(), s(installed)]).is_none());
        assert!(parse(vec![s(&msi), "sha256:abc".into(), s(installed)]).is_none());
        assert!(parse(vec![s(&msi), format!("sha256:{}", "z".repeat(64)), s(installed)]).is_none());
        // Another program to open, or too few or too many arguments.
        assert!(parse(vec![s(&msi), sha.clone(), r"C:\Windows\System32\cmd.exe".into()]).is_none());
        assert!(parse(vec![s(&msi), sha.clone()]).is_none());
        assert!(parse(vec![s(&msi), sha, s(installed), "--more".into()]).is_none());
    }

    fn finish_for(msi: &Path, sha256: &str) -> Finish {
        Finish { msi: msi.to_path_buf(), sha256: sha256.into(), installed: PathBuf::from("UbotCAD.exe") }
    }

    #[test]
    fn a_file_that_is_not_the_one_downloaded_is_never_installed() {
        let (_dir, msi, _) = downloaded();
        let mut ran = 0;
        let result = install_with(&finish_for(&msi, &"0".repeat(64)), &|_| {}, &mut |_, _| {
            ran += 1;
            Ok(0)
        });
        assert_eq!(result, Err(Failure::Invalid));
        assert_eq!(ran, 0);
    }

    #[test]
    fn the_installer_s_exit_code_decides_and_every_stage_is_told() {
        let (_dir, msi, digest) = downloaded();
        let stages = std::cell::RefCell::new(Vec::new());
        let on = |stage: Stage| stages.borrow_mut().push(stage);
        let mut seen = Vec::new();
        let result = install_with(&finish_for(&msi, &digest), &on, &mut |m, log| {
            seen.push((m.to_path_buf(), log.to_path_buf()));
            Ok(3010)
        });
        assert_eq!(result, Ok(()));
        assert_eq!(seen, vec![(msi.clone(), msi.with_extension("log"))]);
        assert_eq!(*stages.borrow(), vec![Stage::Checking, Stage::Done]);

        assert_eq!(install_with(&finish_for(&msi, &digest), &|_| {}, &mut |_, _| Ok(1223)), Err(Failure::Declined));
        assert_eq!(install_with(&finish_for(&msi, &digest), &|_| {}, &mut |_, _| Ok(1603)), Err(Failure::Installer(1603)));
        assert_eq!(
            install_with(&finish_for(&msi, &digest), &|_| {}, &mut |_, _| Err(Failure::NotStarted("x".into()))),
            Err(Failure::NotStarted("x".into()))
        );
    }

    #[test]
    fn a_file_windows_installer_cannot_open_while_held_is_checked_again_and_run_unheld() {
        let (_dir, msi, digest) = downloaded();
        let mut codes = vec![0, PACKAGE_UNOPENABLE].into_iter().rev();
        let mut ran = 0;
        let result = install_with(&finish_for(&msi, &digest), &|_| {}, &mut |_, _| {
            ran += 1;
            Ok(codes.next().unwrap_or(1603))
        });
        assert_eq!((result, ran), (Ok(()), 2));
    }

    #[test]
    fn windows_installer_runs_without_its_own_window_and_logs_line_by_line() {
        assert_eq!(
            elevated_parameters(Path::new(r"C:\Users\An Nguyễn\Temp\UbotCAD-update\UbotCAD-9.9.9.msi"), Path::new(r"C:\t\UbotCAD-9.9.9.log")),
            r#"/i "C:\Users\An Nguyễn\Temp\UbotCAD-update\UbotCAD-9.9.9.msi" /qn /norestart /l*v! "C:\t\UbotCAD-9.9.9.log""#
        );
    }

    #[test]
    fn the_log_is_read_as_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("UbotCAD-9.9.9.log");
        let mut reader = LogReader::default();
        assert_eq!(reader.read(&log), None);
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(utf16("Action start 1: InstallFiles.\n"));
        std::fs::write(&log, &bytes).unwrap();
        assert!(reader.read(&log).unwrap().contains("InstallFiles"));
        assert_eq!(reader.read(&log), None);
        bytes.extend(utf16("Action start 2: InstallFinalize.\n"));
        std::fs::write(&log, &bytes).unwrap();
        assert_eq!(reader.read(&log).as_deref(), Some("Action start 2: InstallFinalize.\n"));
    }
}
