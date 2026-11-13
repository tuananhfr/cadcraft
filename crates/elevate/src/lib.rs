//! Starting a program with administrator rights through Windows' permission prompt (the "runas" verb), hidden, and watching it
//! to its end. The updater uses it for Windows Installer: the prompt then names Windows Installer, a program Windows itself
//! vouches for, and the installer runs with no window of its own while the product's update window shows how it goes.
//!
//! The program is given by its full path and its parameters as one string the caller builds; nothing here goes through a
//! shell. Off Windows there is no such prompt: [`spawn`] says so.
//!
//! The same crate as UbotBIM's (`bimcraft/crates/elevate`); UbotCAD's update window (`apps/cadcraft/src/update_window.rs`) uses it.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::io;
use std::path::Path;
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
    use super::*;

    #[test]
    fn a_path_is_quoted_whole() {
        assert_eq!(quoted(Path::new("C:/Users/An Nguyễn/x.msi")), "\"C:/Users/An Nguyễn/x.msi\"");
    }
}
