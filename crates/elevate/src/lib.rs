//! Starting a program with administrator rights through Windows' permission prompt (the "runas" verb), hidden, and watching it
//! to its end. The updater and the uninstaller use it for Windows Installer, through the product's own program
//! ([`spawn_installer`]): the prompt then shows the product's name and logo, not Windows Installer's, and the installer runs
//! with no window of its own while the product's window shows how it goes.
//!
//! The program is given by its full path and its parameters as one string the caller builds; nothing here goes through a
//! shell. Off Windows there is no such prompt: [`spawn`] says so.
//!
//! The same crate as UbotBIM's (`bimcraft/crates/elevate`); UbotCAD's update window (`apps/cadcraft/src/update_window.rs`) uses it.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Windows' "the operation was cancelled by the user" (ERROR_CANCELLED): what [`spawn`] fails with when the prompt is declined.
pub const DECLINED: i32 = 1223;

/// A program started with administrator rights.
pub struct Elevated {
    #[cfg(windows)]
    process: windows_sys::Win32::Foundation::HANDLE,
}

// The handle is a kernel object's: usable from any thread.
#[allow(unsafe_code)]
// SAFETY: a process handle may be waited on and queried from any thread; it is closed once, in Drop.
unsafe impl Send for Elevated {}

impl Elevated {
    /// Waits up to `limit` for the program to end: its exit code once it has, none while it still runs.
    pub fn wait(&self, limit: Duration) -> io::Result<Option<i32>> {
        imp::wait(self, limit)
    }
}

/// Starts `program` (a full path) with `parameters`, asking Windows for administrator rights first. Fails with
/// [`DECLINED`] as the raw OS error when the prompt is answered No or closed.
pub fn spawn(program: &Path, parameters: &str) -> io::Result<Elevated> {
    imp::spawn(program, parameters)
}

/// The argument a product's program is started with, through the prompt, to run Windows Installer for itself
/// ([`spawn_installer`]); the program answers it first thing with [`serve_installer`].
pub const INSTALLER_FLAG: &str = "--windows-installer";

/// Windows Installer's "invalid command line" (ERROR_INVALID_COMMAND_LINE): what [`serve_installer`] ends with when the
/// arguments after [`INSTALLER_FLAG`] are not one of the two shapes the updater and the uninstaller pass.
pub const INVALID_COMMAND_LINE: i32 = 1639;

/// Starts Windows Installer with `parameters` and administrator rights, asking through the product's own program so that
/// Windows' prompt shows the product (`name`, e.g. "Ubot3D", and the program's icon, its logo) rather than Windows Installer.
/// The running program, a copy outside the install folder, is copied beside itself as `<name>.exe` (the name the prompt
/// shows) and that copy is started with [`INSTALLER_FLAG`] and `parameters`; it runs Windows Installer and ends with its exit
/// code. Where no such copy is made (the installed program itself, which a removal must be free to delete),
/// `installer` itself is asked for, as before.
pub fn spawn_installer(installer: &Path, name: &str, parameters: &str) -> io::Result<Elevated> {
    match std::env::current_exe().ok().and_then(|me| named_copy(&me, name)) {
        Some(program) => spawn(&program, &format!("{INSTALLER_FLAG} {parameters}")),
        None => spawn(installer, parameters),
    }
}

/// `exe` copied beside itself as `<name>.exe`, when `exe` is a copy an update or a removal runs from (its name says
/// `-update` or `-uninstall`, in a temporary folder of its own); none for the installed program itself (wherever it was
/// installed: a removal must be free to delete it) or when the copy cannot be made.
fn named_copy(exe: &Path, name: &str) -> Option<PathBuf> {
    let stem = exe.file_stem()?.to_string_lossy().to_lowercase();
    let work_copy = stem.contains("-update") || stem.contains("-uninstall");
    if !work_copy || name.is_empty() || name.contains(['\\', '/', ':']) {
        return None;
    }
    let program = exe.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(exe, &program).ok().map(|_| program)
}

/// What `args` (a program's, after its own name) ask of Windows Installer: none when they do not start with
/// [`INSTALLER_FLAG`]; the installer's arguments when they are exactly one of the two shapes [`spawn_installer`] is given
/// (install a `.msi` file, or remove a product by its code, with no interface, no restart and a log); an error otherwise.
pub fn installer_request(args: impl IntoIterator<Item = OsString>) -> Option<Result<Vec<OsString>, String>> {
    let mut args = args.into_iter();
    if args.next()? != INSTALLER_FLAG {
        return None;
    }
    let rest: Vec<OsString> = args.collect();
    let text: Vec<Option<&str>> = rest.iter().map(|a| a.to_str()).collect();
    let shaped = match text.as_slice() {
        [Some("/i"), Some(msi), Some("/qn"), Some("/norestart"), Some("/l*v!"), Some(log)] => {
            msi.to_ascii_lowercase().ends_with(".msi") && !log.is_empty()
        }
        [Some("/x"), Some(code), Some("/qn"), Some("/norestart"), Some("/l*v!"), Some(log)] => product_code(code) && !log.is_empty(),
        _ => false,
    };
    Some(if shaped { Ok(rest) } else { Err(format!("{INSTALLER_FLAG}: không đúng tham số cho Windows Installer")) })
}

/// A Windows Installer product code: `{8-4-4-4-12}` hexadecimal digits in braces.
fn product_code(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else { return false };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5 && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// For a program's `main`, before anything else: when its arguments are [`INSTALLER_FLAG`] and an installer request, runs
/// Windows Installer (from System32) with them, waits, and gives its exit code for the program to end with
/// (`std::process::exit`, as the codes go past 255); [`INVALID_COMMAND_LINE`] for a request of any other shape; none when
/// the arguments ask for something else.
pub fn serve_installer(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
    let request = installer_request(args)?;
    let installer =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("msiexec"), |root| Path::new(&root).join("System32").join("msiexec.exe"));
    Some(match request {
        Ok(rest) => Command::new(installer).args(rest).status().ok().and_then(|status| status.code()).unwrap_or(1603),
        Err(_) => INVALID_COMMAND_LINE,
    })
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use super::Elevated;
    use std::ffi::OsStr;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    pub fn spawn(program: &Path, parameters: &str) -> io::Result<Elevated> {
        let (verb, file, params) = (wide(OsStr::new("runas")), wide(program.as_os_str()), wide(OsStr::new(parameters)));
        // SAFETY: every pointer handed to ShellExecuteExW points into a NUL-terminated buffer that outlives the call; the
        // structure is zeroed (a valid state for every field) and its size set; COM is initialised for this thread first, as
        // ShellExecuteExW asks (a second initialisation on the same thread is harmless and reported, not an error).
        unsafe {
            CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = u32::try_from(std::mem::size_of::<SHELLEXECUTEINFOW>()).unwrap_or(u32::MAX);
            info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = params.as_ptr();
            info.nShow = SW_HIDE;
            if ShellExecuteExW(&mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            if info.hProcess.is_null() {
                return Err(io::Error::other("Windows started no process"));
            }
            Ok(Elevated { process: info.hProcess })
        }
    }

    pub fn wait(elevated: &Elevated, limit: Duration) -> io::Result<Option<i32>> {
        let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the handle is the process ShellExecuteExW gave and Drop has not closed it (it takes `self` by value).
        unsafe {
            match WaitForSingleObject(elevated.process, millis) {
                WAIT_OBJECT_0 => {
                    let mut code = 0u32;
                    if GetExitCodeProcess(elevated.process, &mut code) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(Some(code as i32))
                }
                WAIT_TIMEOUT => Ok(None),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    impl Drop for Elevated {
        fn drop(&mut self) {
            // SAFETY: closed exactly once; the handle is not used after this.
            unsafe {
                CloseHandle(self.process);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Elevated;
    use std::io;
    use std::path::Path;
    use std::time::Duration;

    pub fn spawn(_program: &Path, _parameters: &str) -> io::Result<Elevated> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "administrator prompts are Windows'"))
    }

    pub fn wait(_elevated: &Elevated, _limit: Duration) -> io::Result<Option<i32>> {
        Ok(Some(0))
    }
}

/// `path` as one parameter of a Windows command line: in double quotes (a Windows path holds no quote, so none is escaped).
pub fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_the_two_installer_shapes_are_served() {
        let install =
            os(&["--windows-installer", "/i", r"C:\T\bimcraft-update-1\ubot3d-0.3.0.msi", "/qn", "/norestart", "/l*v!", r"C:\T\install.log"]);
        assert_eq!(installer_request(install.clone()).unwrap().unwrap(), install[1..].to_vec());
        let remove = os(&["--windows-installer", "/x", "{AA23CB1D-A79C-40C8-BA2D-C4BAC9B73929}", "/qn", "/norestart", "/l*v!", "u.log"]);
        assert!(installer_request(remove).unwrap().is_ok());
        assert!(installer_request(os(&[])).is_none());
        assert!(installer_request(os(&["--uninstall", "{AA23CB1D-A79C-40C8-BA2D-C4BAC9B73929}"])).is_none());
        for bad in [
            os(&["--windows-installer"]),
            os(&["--windows-installer", "/i", "x.exe", "/qn", "/norestart", "/l*v!", "l.log"]),
            os(&["--windows-installer", "/x", "{nope}", "/qn", "/norestart", "/l*v!", "l.log"]),
            os(&["--windows-installer", "/i", "x.msi", "/qb", "/norestart", "/l*v!", "l.log"]),
            os(&["--windows-installer", "/i", "x.msi", "/qn", "/norestart", "/l*v!", "l.log", "TRANSFORMS=evil.mst"]),
            os(&["--windows-installer", "/a", "x.msi", "/qn", "/norestart", "/l*v!", "l.log"]),
        ] {
            assert!(installer_request(bad.clone()).unwrap().is_err(), "{bad:?}");
            assert_eq!(serve_installer(bad), Some(INVALID_COMMAND_LINE));
        }
    }

    #[test]
    fn the_prompt_is_asked_for_a_copy_named_for_the_product() {
        let dir = std::env::temp_dir().join(format!("ubot-elevate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("ubot3d-update{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&exe, b"program").unwrap();
        let named = named_copy(&exe, "Ubot3D").unwrap();
        assert_eq!(named, dir.join(format!("Ubot3D{}", std::env::consts::EXE_SUFFIX)));
        assert_eq!(std::fs::read(&named).unwrap(), b"program");
        assert!(named_copy(&named, "Ubot3D").is_none(), "the installed program is never copied over or run for this");
        assert!(named_copy(&dir.join("ubotcad-updater-42.exe"), "UbotCAD").is_none(), "no such file: no copy");
        assert!(named_copy(&exe, r"..\x").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_is_quoted_whole() {
        assert_eq!(quoted(Path::new("C:/Users/An Nguyễn/x.msi")), "\"C:/Users/An Nguyễn/x.msi\"");
    }
}
