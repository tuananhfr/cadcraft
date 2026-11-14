//! Uninstalling UbotCAD in its own window (Windows MSI installs only), instead of Windows Installer's grey "Are you sure…" box
//! and progress bar.
//!
//! The MSI hides Windows Installer's own entry in Settings ▸ Apps (`ARPSYSTEMCOMPONENT`) and writes UbotCAD's
//! (`Software\Microsoft\Windows\CurrentVersion\Uninstall\UbotCAD`, see `packaging/windows/cadcraft.wxs`), whose Uninstall runs
//! `"UbotCAD.exe" --uninstall {ProductCode}`. Windows Installer cannot remove the program that is running, so that start copies
//! the program into a fresh folder of its own under `%TEMP%` and starts the copy with `--uninstall-run {ProductCode}`. The copy
//! shows the uninstall window (`uninstall_window.rs`): it asks, has Windows ask for permission, runs `msiexec /x` with no
//! interface of its own, follows its log, and says how it went. When no window can open, Windows Installer's own uninstall
//! (`msiexec /x {ProductCode}`, with its interface) runs instead.
//!
//! The program can be started with these arguments by anyone, so the product code must be exactly one, `{8-4-4-4-12}` hex
//! digits in braces, and a product code that Windows lists under another name than UbotCAD's is refused.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::self_update::{hide_window, parse_reg_value, registered_install_folder, same_file, system32};
use crate::update_progress;

/// The argument Settings ▸ Apps starts UbotCAD with: `--uninstall {ProductCode}`.
pub const UNINSTALL_ARG: &str = "--uninstall";
/// The argument the copy in `%TEMP%` is started with: `--uninstall-run {ProductCode}`.
pub const RUN_ARG: &str = "--uninstall-run";
/// The copy's name in its folder.
pub const COPY_NAME: &str = "UbotCAD-uninstall.exe";
/// The copy's folder under `%TEMP%`: this, the process id and the time in nanoseconds.
const DIR_PREFIX: &str = "ubotcad-uninstall-";
/// What the program exits with for arguments it refuses (Windows' ERROR_INVALID_PARAMETER).
pub const BAD_ARGUMENTS: i32 = 87;
/// What the program exits with when the user cancels (Windows Installer's ERROR_INSTALL_USEREXIT).
pub const CANCELLED: i32 = 1602;
/// What the program exits with when Windows Installer could not be started (ERROR_INSTALL_FAILURE).
const NOT_STARTED: i32 = 1603;
/// The name UbotCAD has in Windows' list of installed programs.
const PRODUCT_NAME: &str = "UbotCAD";
/// Copies of earlier uninstalls older than this are cleared when another starts.
const STALE: Duration = Duration::from_secs(60 * 60);

/// What the arguments ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `--uninstall {GUID}`: from Settings ▸ Apps; copies the program to `%TEMP%` first when it runs from the install folder.
    Start(String),
    /// `--uninstall-run {GUID}`: show the uninstall window.
    Run(String),
}

/// Whether `text` is a Windows Installer product code: `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, hex digits, braces included.
pub fn is_product_code(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else { return false };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5 && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Why arguments are refused, for the user.
pub fn refusal() -> String {
    "UbotCAD không nhận yêu cầu gỡ cài đặt này: mã sản phẩm phải có dạng {XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}. \
     Hãy gỡ UbotCAD trong Cài đặt Windows ▸ Ứng dụng."
        .into()
}

/// What refusing a product code that is not UbotCAD's says.
fn not_ubotcad() -> String {
    "Mã sản phẩm này không phải của UbotCAD, nên UbotCAD không gỡ nó.".into()
}

/// The request in the program's arguments (without the program's own name), if they make one: none when the first is neither
/// [`UNINSTALL_ARG`] nor [`RUN_ARG`] (an ordinary start); why not when what follows is not exactly one product code.
pub fn parse_args(mut args: impl Iterator<Item = String>) -> Option<Result<Request, String>> {
    let run = match args.next()?.as_str() {
        UNINSTALL_ARG => false,
        RUN_ARG => true,
        _ => return None,
    };
    let (code, extra) = (args.next(), args.next());
    Some(match (code, extra) {
        (Some(code), None) if is_product_code(&code) => Ok(if run { Request::Run(code) } else { Request::Start(code) }),
        _ => Err(refusal()),
    })
}

/// The parameters Windows Installer is started with: uninstall `code`, no interface of its own, no restart, a verbose log flushed
/// line by line (so the window can follow it).
pub fn msiexec_parameters(code: &str, log: &Path) -> String {
    format!("/x {code} /qn /norestart /l*v! {}", ubot_elevate::quoted(log))
}

/// Why UbotCAD was not uninstalled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The permission prompt was answered No (or closed).
    Declined,
    /// Another installation is running (Windows Installer 1618).
    Busy,
    /// Windows Installer could not be started: the reason.
    NotStarted(String),
    /// Windows Installer exited with this code.
    Installer(i32),
}

impl Failure {
    /// The reason in Vietnamese, for the window: `name` is the product.
    pub fn message(&self, name: &str) -> String {
        let kept = format!("{name} vẫn còn trên máy.");
        match self {
            Failure::Declined => format!("Windows chưa được cho phép gỡ cài đặt. {kept}"),
            Failure::Busy => format!("Windows đang chạy một bộ cài khác. Hãy đợi bộ cài đó xong rồi bấm Thử lại. {kept}"),
            Failure::NotStarted(why) => format!("Không khởi động được trình cài đặt của Windows ({why}). {kept}"),
            Failure::Installer(code) => format!("Trình cài đặt của Windows dừng với mã {code}. {kept}"),
        }
    }

    /// What the program exits with after this failure.
    pub fn exit_code(&self) -> i32 {
        match self {
            Failure::Declined => CANCELLED,
            Failure::Busy => 1618,
            Failure::NotStarted(_) => NOT_STARTED,
            Failure::Installer(code) => *code,
        }
    }
}

impl From<update_progress::Failure> for Failure {
    /// Starting Windows Installer fails the same way for an update and an uninstall.
    fn from(failure: update_progress::Failure) -> Self {
        match failure {
            update_progress::Failure::Declined => Failure::Declined,
            update_progress::Failure::Busy => Failure::Busy,
            update_progress::Failure::NotStarted(why) => Failure::NotStarted(why),
            update_progress::Failure::Invalid => Failure::Installer(1620),
            update_progress::Failure::Installer(code) => Failure::Installer(code),
        }
    }
}

/// What Windows Installer's exit code means for an uninstall: gone (whether Windows must restart to remove the last files), or
/// why not. "This product is not installed" (1605) counts as gone.
pub fn outcome(code: i32) -> Result<bool, Failure> {
    match code {
        0 | 1605 => Ok(false),
        1641 | 3010 => Ok(true),
        1223 | 1602 => Err(Failure::Declined),
        1618 => Err(Failure::Busy),
        other => Err(Failure::Installer(other)),
    }
}

/// What the done page says: `name` is the product; `restart` when Windows must restart to remove the last files.
pub fn done_message(name: &str, restart: bool) -> String {
    if restart {
        format!("Đã gỡ {name} khỏi máy. Hãy khởi động lại máy để xoá hết các tệp còn lại.")
    } else {
        format!("Đã gỡ {name} khỏi máy.")
    }
}

/// The name of a copy's folder: [`DIR_PREFIX`], the process id and the time in nanoseconds, so each start has its own.
fn copy_dir_name(pid: u32, nanos: u128) -> String {
    format!("{DIR_PREFIX}{pid}-{nanos}")
}

/// Whether `dir` is a copy's folder by its name.
fn is_copy_dir_name(name: &str) -> bool {
    name.strip_prefix(DIR_PREFIX).and_then(|rest| rest.split_once('-')).is_some_and(|(pid, nanos)| {
        let digits = |s: &str| !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_digit());
        digits(pid) && digits(nanos)
    })
}

/// Whether `exe` runs from the install folder `folder` (as the MSI recorded it), where Windows Installer must delete it; when the
/// folder is unknown, it may be, so yes.
fn runs_from(exe: &Path, folder: Option<&Path>) -> bool {
    match (exe.parent(), folder) {
        (Some(dir), Some(folder)) => same_file(dir, folder),
        _ => true,
    }
}

/// Whether Windows lists `code` under another name than UbotCAD's: `display_name` is its DisplayName, none when it lists no such
/// product (it may be gone already, which the uninstall then says).
fn names_another_product(display_name: Option<&str>) -> bool {
    display_name.is_some_and(|name| !name.trim().eq_ignore_ascii_case(PRODUCT_NAME))
}

/// The DisplayName Windows Installer recorded for `code` (a checked product code), if any.
fn registered_name(code: &str) -> Option<String> {
    let key = format!(r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\{code}");
    let mut command = Command::new(system32("reg.exe"));
    command.args(["query", &key, "/v", "DisplayName"]).stdin(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut command);
    let output = command.output().ok()?;
    output.status.success().then(|| parse_reg_value(&String::from_utf8_lossy(&output.stdout), "DisplayName")).flatten()
}

/// The command line (after `cmd.exe`) that removes a copy's folder `dir` a few seconds after the copy has exited; none for a path
/// the command line could misread (a quote or a percent sign in it), whose folder then stays for the next uninstall to clear.
fn removal_command(dir: &Path) -> Option<String> {
    let text = dir.to_str()?;
    let readable = !text.is_empty() && !text.contains(['"', '%', '\r', '\n', '\0']);
    readable.then(|| format!("/d /v:off /c ping -n 4 127.0.0.1 >nul & rd /s /q \"{text}\""))
}

/// The folder the window works in (its log, eframe's file): the copy's own, which it removes when done.
pub struct Work {
    pub dir: PathBuf,
    /// Whether the folder is a copy's, to be removed once the uninstall is over.
    own: bool,
}

impl Work {
    pub fn log(&self) -> PathBuf {
        self.dir.join("uninstall.log")
    }
}

/// Where this start works: the copy's folder when this program is a copy in one, else a fresh folder of its own (or `%TEMP%`
/// itself when none can be made).
fn work() -> Work {
    let temp = std::env::temp_dir();
    let exe_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    if let Some(dir) = exe_dir
        && dir.file_name().and_then(|n| n.to_str()).is_some_and(is_copy_dir_name)
        && dir.parent().is_some_and(|parent| same_file(parent, &temp))
    {
        return Work { dir, own: true };
    }
    match fresh_dir(&temp) {
        Ok(dir) => Work { dir, own: true },
        Err(_) => Work { dir: temp, own: false },
    }
}

/// A new, empty folder for a copy under `temp`.
fn fresh_dir(temp: &Path) -> std::io::Result<PathBuf> {
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = temp.join(copy_dir_name(std::process::id(), nanos));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// Copies this program to a fresh folder under `%TEMP%` and starts the copy with `--uninstall-run code`, so Windows Installer can
/// delete the installed program.
fn relaunch_from_temp(code: &str) -> std::io::Result<()> {
    let dir = fresh_dir(&std::env::temp_dir())?;
    let copy = dir.join(COPY_NAME);
    let started = std::fs::copy(std::env::current_exe()?, &copy)
        .and_then(|_| Command::new(&copy).arg(RUN_ARG).arg(code).current_dir(&dir).stdin(Stdio::null()).spawn());
    if let Err(e) = started {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(())
}

/// Clears the folders of earlier uninstalls (older than [`STALE`]), but not `keep`.
fn clear_stale_copies(keep: &Path) {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten().take(10_000) {
        let path = entry.path();
        let stale = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > STALE);
        if stale && entry.file_name().to_str().is_some_and(is_copy_dir_name) && entry.file_type().is_ok_and(|t| t.is_dir()) && path != keep {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Removes the copy's folder once this program has exited (it cannot delete itself while it runs).
fn remove_after_exit(dir: &Path) {
    let Some(line) = removal_command(dir) else { return };
    let mut command = Command::new(system32("cmd.exe"));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut command, line);
    #[cfg(not(windows))]
    let _ = line;
    command.current_dir(std::env::temp_dir()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hide_window(&mut command);
    let _ = command.spawn();
}

/// Says why the request is refused: on standard error and in a message box (the app has no console).
fn refuse(message: &str) {
    eprintln!("UbotCAD: {message}");
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Gỡ cài đặt UbotCAD")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// Windows Installer's own uninstall, with its interface: what runs when no window can open. Its exit code.
fn uninstall_plainly(code: &str) -> i32 {
    match Command::new(system32("msiexec.exe")).arg("/x").arg(code).stdin(Stdio::null()).status() {
        Ok(status) => status.code().unwrap_or(NOT_STARTED),
        Err(e) => {
            eprintln!("UbotCAD: could not start Windows Installer: {e}");
            NOT_STARTED
        }
    }
}

/// Does what [`parse_args`] found and returns the program's exit code.
pub fn main(request: Result<Request, String>) -> i32 {
    let request = match request {
        Ok(request) => request,
        Err(message) => {
            refuse(&message);
            return BAD_ARGUMENTS;
        }
    };
    let (Request::Start(code) | Request::Run(code)) = &request;
    if names_another_product(registered_name(code).as_deref()) {
        refuse(&not_ubotcad());
        return BAD_ARGUMENTS;
    }
    if let Request::Start(code) = &request {
        let folder = registered_install_folder().map(PathBuf::from);
        let from_install = std::env::current_exe().map_or(true, |exe| runs_from(&exe, folder.as_deref()));
        if from_install {
            match relaunch_from_temp(code) {
                Ok(()) => return 0,
                // From here, then: Windows Installer removes the program once it has exited, or after a restart.
                Err(e) => eprintln!("UbotCAD: could not copy the uninstaller to the temporary folder: {e}"),
            }
        }
    }
    run(code)
}

/// The uninstall window for `code`, or Windows Installer's own when no window can open; the exit code.
fn run(code: &str) -> i32 {
    let work = work();
    clear_stale_copies(&work.dir);
    let exit = match crate::uninstall_window::run(&crate::update_window::UBOTCAD, code, &work) {
        Some(exit) => exit,
        None => uninstall_plainly(code),
    };
    // The log stays after a failure, for whoever looks into it; the next uninstall clears it.
    let failed = !matches!(exit, 0 | CANCELLED | 1605 | 1641 | 3010);
    if work.own && !failed {
        remove_after_exit(&work.dir);
    }
    exit
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0}";

    #[test]
    fn a_product_code_is_exactly_a_guid_in_braces() {
        assert!(is_product_code(CODE));
        assert!(is_product_code("{0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0}"));
        for bad in [
            "",
            "{}",
            "0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0",
            "0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0}",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F}",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F00}",
            "{0F1E2D3C4B5A-6978-8796-A5B4C3D2E1F0}",
            "{0F1E2D3C-4B5A-6978-8796-A5B4-C3D2E1F0}",
            "{0F1E2D3G-4B5A-6978-8796-A5B4C3D2E1F0}",
            "{ 0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0}",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0} ",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0}&calc",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0} /i x.msi",
            "{0F1E2D3C-4B5A-6978-8796-A5B4C3D2É1F}",
            "{-4B5A-6978-8796-A5B4C3D2E1F0}",
            "{0F1E2D3C--4B5A-6978-8796-A5B4C3D2E1F0}",
        ] {
            assert!(!is_product_code(bad), "{bad:?}");
        }
    }

    fn args(list: &[&str]) -> Option<Result<Request, String>> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn the_arguments_ask_for_an_uninstall_only_with_exactly_one_product_code() {
        assert_eq!(args(&["--uninstall", CODE]), Some(Ok(Request::Start(CODE.into()))));
        assert_eq!(args(&["--uninstall-run", CODE]), Some(Ok(Request::Run(CODE.into()))));
        // Not ours: an ordinary start.
        assert_eq!(args(&[]), None);
        assert_eq!(args(&["drawing.dxf"]), None);
        assert_eq!(args(&["--sample", "--uninstall", CODE]), None);
        assert_eq!(args(&["--UNINSTALL", CODE]), None);
        // Ours, but refused.
        for bad in [
            vec!["--uninstall"],
            vec!["--uninstall", "notaguid"],
            vec!["--uninstall-run", ""],
            vec!["--uninstall", CODE, "--more"],
            vec!["--uninstall-run", CODE, CODE],
        ] {
            assert_eq!(args(&bad), Some(Err(refusal())), "{bad:?}");
        }
        assert!(refusal().contains("mã sản phẩm"));
    }

    #[test]
    fn windows_installer_uninstalls_without_its_own_window_and_logs_line_by_line() {
        assert_eq!(
            msiexec_parameters(CODE, Path::new(r"C:\Users\An Nguyễn\AppData\Local\Temp\ubotcad-uninstall-7-9\uninstall.log")),
            r#"/x {0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0} /qn /norestart /l*v! "C:\Users\An Nguyễn\AppData\Local\Temp\ubotcad-uninstall-7-9\uninstall.log""#
        );
    }

    #[test]
    fn exit_codes_say_whether_ubotcad_is_gone() {
        assert_eq!(outcome(0), Ok(false));
        assert_eq!(outcome(1605), Ok(false), "already not installed counts as gone");
        assert_eq!(outcome(3010), Ok(true));
        assert_eq!(outcome(1641), Ok(true));
        assert_eq!(outcome(1223), Err(Failure::Declined));
        assert_eq!(outcome(1602), Err(Failure::Declined));
        assert_eq!(outcome(1618), Err(Failure::Busy));
        assert_eq!(outcome(1603), Err(Failure::Installer(1603)));
        assert_eq!(outcome(-1), Err(Failure::Installer(-1)));
        assert_eq!(outcome(i32::MIN), Err(Failure::Installer(i32::MIN)));
    }

    #[test]
    fn every_page_s_words_are_vietnamese_and_a_failure_says_ubotcad_stays() {
        assert_eq!(done_message("UbotCAD", false), "Đã gỡ UbotCAD khỏi máy.");
        assert_eq!(done_message("UbotCAD", true), "Đã gỡ UbotCAD khỏi máy. Hãy khởi động lại máy để xoá hết các tệp còn lại.");
        assert_eq!(Failure::Declined.message("UbotCAD"), "Windows chưa được cho phép gỡ cài đặt. UbotCAD vẫn còn trên máy.");
        assert_eq!(Failure::Installer(1603).message("UbotCAD"), "Trình cài đặt của Windows dừng với mã 1603. UbotCAD vẫn còn trên máy.");
        for failure in [Failure::Declined, Failure::Busy, Failure::NotStarted("x".into()), Failure::Installer(5)] {
            assert!(failure.message("UbotCAD").ends_with("UbotCAD vẫn còn trên máy."), "{failure:?}");
            assert_ne!(failure.exit_code(), 0);
        }
        assert_eq!(Failure::Installer(1603).exit_code(), 1603);
        assert_eq!(Failure::from(update_progress::Failure::Declined), Failure::Declined);
        assert_eq!(Failure::from(update_progress::Failure::NotStarted("x".into())), Failure::NotStarted("x".into()));
    }

    #[test]
    fn a_copy_s_folder_is_its_own_and_known_by_its_name() {
        let name = copy_dir_name(4242, 1_731_000_000_123_456_789);
        assert_eq!(name, "ubotcad-uninstall-4242-1731000000123456789");
        assert!(is_copy_dir_name(&name));
        for other in [
            "ubotcad-uninstall-",
            "ubotcad-uninstall-1",
            "ubotcad-uninstall-1-",
            "ubotcad-uninstall-a-1",
            "UbotCAD-update",
            "ubotcad-uninstall-1-2-3",
        ] {
            assert!(!is_copy_dir_name(other), "{other}");
        }
    }

    #[test]
    fn the_program_moves_out_of_the_install_folder_unless_it_already_is() {
        let install = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let exe = install.path().join("UbotCAD.exe");
        std::fs::write(&exe, b"x").unwrap();
        let copy = elsewhere.path().join(COPY_NAME);
        std::fs::write(&copy, b"x").unwrap();
        assert!(runs_from(&exe, Some(install.path())));
        assert!(!runs_from(&copy, Some(install.path())));
        assert!(runs_from(&copy, None), "an unknown install folder may be this one");
    }

    #[test]
    fn only_a_product_listed_under_another_name_is_refused() {
        assert!(!names_another_product(Some("UbotCAD")));
        assert!(!names_another_product(Some(" ubotcad ")));
        assert!(!names_another_product(None));
        assert!(names_another_product(Some("UbotBIM")));
        assert!(names_another_product(Some("")));
        assert!(not_ubotcad().contains("không phải của UbotCAD"));
    }

    #[test]
    fn the_copy_s_folder_goes_after_it_exits_unless_the_path_could_be_misread() {
        assert_eq!(
            removal_command(Path::new(r"C:\Users\An Nguyễn & Co\AppData\Local\Temp\ubotcad-uninstall-1-2")).as_deref(),
            Some(r#"/d /v:off /c ping -n 4 127.0.0.1 >nul & rd /s /q "C:\Users\An Nguyễn & Co\AppData\Local\Temp\ubotcad-uninstall-1-2""#)
        );
        assert_eq!(removal_command(Path::new(r"C:\Users\100%\Temp\ubotcad-uninstall-1-2")), None);
        assert_eq!(removal_command(Path::new("C:\\Users\\a\"b\\ubotcad-uninstall-1-2")), None);
        assert_eq!(removal_command(Path::new("")), None);
    }
}
