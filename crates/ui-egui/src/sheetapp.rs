//! The program that opens a linked workbook (UbotCAD P0 Embedded Interoperability, R03/W05).
//!
//! ERPCons Sheets, then the ERPCons Office suite, are found from their default folders (per user
//! and per machine) and from their Windows registrations (App Paths and the `.xlsx` ProgID, per
//! user and per machine, both views); no single install folder is assumed. Without them the
//! workbook opens in the app Windows associates with `.xlsx` (Excel Office). Only a local
//! executable of the expected name is ever started, with the workbook as its one argument.
//! Editing a cell never needs any of them: the Edit Table Cell dialog edits the drawing itself.
use std::path::{Path, PathBuf};

pub const SHEETS_EXE: &str = "sheetsErpcons.exe";
pub const OFFICE_EXE: &str = "officeErpcons.exe";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum App {
    Sheets(PathBuf),
    Office(PathBuf),
    /// The program Windows opens `.xlsx` files with.
    Default,
}

impl App {
    /// The label of the button that opens the workbook.
    pub fn open_label(&self) -> &'static str {
        match self {
            App::Sheets(_) => crate::tl!("Open in ERPCons Sheets"),
            App::Office(_) => crate::tl!("Open in ERPCons Office"),
            App::Default => crate::tl!("Open in Excel Office"),
        }
    }
}

/// A local, existing program named `name`: no network share, device path or other program.
pub fn valid(p: &Path, name: &str) -> bool {
    let Some(s) = p.to_str() else { return false };
    let b = s.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'/' | b'\\')
        && !s[2..].contains(':')
        && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
        && p.is_file()
}

/// The program a registered command line runs: its quoted first part, or the text up to `.exe`.
pub fn command_exe(cmd: &str) -> Option<PathBuf> {
    let c = cmd.trim();
    let exe = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        let end = c.to_ascii_lowercase().find(".exe")?.checked_add(4)?;
        c.get(..end)?
    };
    let exe = exe.trim();
    (!exe.is_empty()).then(|| PathBuf::from(expand(exe)))
}

/// `%NAME%` replaced by the environment variable (registry REG_EXPAND_SZ values).
fn expand(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(rest.get(..i).unwrap_or_default());
        let after = rest.get(i + 1..).unwrap_or_default();
        match after.find('%') {
            Some(j) => {
                let name = after.get(..j).unwrap_or_default();
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = after.get(j + 1..).unwrap_or_default();
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The value of the `(Default)` line of `reg query KEY /ve` output.
pub fn reg_default(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let l = line.trim();
        let i = l.find("REG_EXPAND_SZ").map(|i| i + "REG_EXPAND_SZ".len()).or_else(|| l.find("REG_SZ").map(|i| i + "REG_SZ".len()))?;
        let v = l.get(i..)?.trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// Default install folders of `exe` in the ERPCons `folder`: per user, then per machine.
fn folders(folder: &str, exe: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(d) = std::env::var_os("LOCALAPPDATA") {
        out.push(PathBuf::from(d).join("Programs").join("ERPCons").join(folder).join(exe));
    }
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(d) = std::env::var_os(var) {
            out.push(PathBuf::from(d).join("ERPCons").join(folder).join(exe));
        }
    }
    out
}

#[cfg(windows)]
fn reg_query(key: &str) -> Option<String> {
    reg_value(key, None)
}

/// A string value of a registry key: `name`, or the key's `(Default)` value.
#[cfg(windows)]
pub(crate) fn reg_value(key: &str, name: Option<&str>) -> Option<String> {
    use std::{os::windows::process::CommandExt, process::Command, process::Stdio};
    let reg = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32").join("reg.exe");
    if !reg.is_absolute() {
        return None;
    }
    let mut command = Command::new(reg);
    command.args(["query", key]);
    match name {
        Some(name) => command.args(["/v", name]),
        None => command.arg("/ve"),
    };
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).output().ok()?;
    output.status.success().then(|| reg_default(&String::from_utf8_lossy(&output.stdout))).flatten()
}

#[cfg(not(windows))]
pub(crate) fn reg_value(_: &str, _: Option<&str>) -> Option<String> {
    None
}

/// The programs `exe` (ProgID `progid`) is registered as, per user then per machine.
#[cfg(windows)]
fn registered(exe: &str, progid: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in [r"HKCU\Software", r"HKLM\Software", r"HKLM\Software\WOW6432Node"] {
        if let Some(v) = reg_query(&format!(r"{root}\Microsoft\Windows\CurrentVersion\App Paths\{exe}")) {
            out.push(PathBuf::from(expand(v.trim_matches('"'))));
        }
        if let Some(p) = reg_query(&format!(r"{root}\Classes\{progid}\shell\open\command")).as_deref().and_then(command_exe) {
            out.push(p);
        }
    }
    out
}

#[cfg(not(windows))]
fn registered(_: &str, _: &str) -> Vec<PathBuf> {
    Vec::new()
}

fn first(exe: &str, folder: &str, progid: &str) -> Option<PathBuf> {
    folders(folder, exe).into_iter().find(|p| valid(p, exe)).or_else(|| registered(exe, progid).into_iter().find(|p| valid(p, exe)))
}

/// ERPCons Sheets, when installed.
pub fn sheets() -> Option<PathBuf> {
    first(SHEETS_EXE, "Sheets", "ERPCons.Sheets.xlsx")
}

/// ERPCons Office, when installed.
pub fn office() -> Option<PathBuf> {
    first(OFFICE_EXE, "Office", "ERPCons.Office.xlsx")
}

/// The program that opens linked workbooks on this computer.
pub fn find() -> App {
    if let Some(p) = sheets() {
        return App::Sheets(p);
    }
    if let Some(p) = office() {
        return App::Office(p);
    }
    App::Default
}

/// Open `workbook` (an existing local .xlsx file) with `app`.
pub fn open(app: &App, workbook: &Path) -> Result<(), String> {
    let (exe, name) = match app {
        App::Sheets(p) => (p.clone(), SHEETS_EXE),
        App::Office(p) => (p.clone(), OFFICE_EXE),
        App::Default => {
            let Some(root) = std::env::var_os("SystemRoot") else { return Err(crate::tl!("No program opens .xlsx files on this computer.").into()) };
            (PathBuf::from(root).join("explorer.exe"), "explorer.exe")
        }
    };
    if !valid(&exe, name) {
        return Err(crate::tl!("No program opens .xlsx files on this computer.").into());
    }
    std::process::Command::new(exe).arg(workbook).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn registered_commands_name_their_program() {
        assert_eq!(
            command_exe(r#""C:\Apps\ERPCons\Sheets\sheetsErpcons.exe" "%1""#),
            Some(PathBuf::from(r"C:\Apps\ERPCons\Sheets\sheetsErpcons.exe"))
        );
        assert_eq!(
            command_exe(r"C:\Program Files\ERPCons\Office\officeErpcons.exe %1"),
            Some(PathBuf::from(r"C:\Program Files\ERPCons\Office\officeErpcons.exe"))
        );
        assert_eq!(command_exe("   "), None);
        assert_eq!(command_exe("rundll32 shell32"), None);
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Classes\\ERPCons.Sheets.xlsx\\shell\\open\\command\r\n    (Default)    REG_SZ    \"C:\\Users\\Trần Văn\\AppData\\Local\\Programs\\ERPCons\\Sheets\\sheetsErpcons.exe\" \"%1\"\r\n";
        let v = reg_default(out).unwrap();
        assert_eq!(command_exe(&v), Some(PathBuf::from(r"C:\Users\Trần Văn\AppData\Local\Programs\ERPCons\Sheets\sheetsErpcons.exe")));
        assert_eq!(reg_default("    (Mặc định)    REG_EXPAND_SZ    %ProgramFiles%\\x.exe"), Some(r"%ProgramFiles%\x.exe".into()));
    }

    #[test]
    fn only_local_programs_of_the_expected_name_run() {
        let dir = std::env::temp_dir().join(format!("cc-sheetapp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(SHEETS_EXE);
        std::fs::write(&exe, b"").unwrap();
        if cfg!(windows) {
            assert!(valid(&exe, SHEETS_EXE));
            assert!(!valid(&exe, OFFICE_EXE));
        }
        assert!(!valid(Path::new(r"\\server\share\sheetsErpcons.exe"), SHEETS_EXE));
        assert!(!valid(&dir.join("missing").join(SHEETS_EXE), SHEETS_EXE));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn environment_names_expand() {
        let home = std::env::var("PATH").unwrap_or_default();
        assert_eq!(expand("%PATH%"), home);
        assert_eq!(expand("100%"), "100%");
        assert_eq!(expand("%NO_SUCH_VAR_UBOT%\\a"), "%NO_SUCH_VAR_UBOT%\\a");
    }
}
