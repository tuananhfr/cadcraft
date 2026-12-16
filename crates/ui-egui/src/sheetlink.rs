//! Link pasted cells to the workbook they came from: the one open in ERPCons Sheets or ERPCons
//! Office (found by its window title and recent files), or the saved
//! local workbook Excel names in its clipboard (`SourceURL`). Only a complete, unique rectangle
//! that the saved file holds exactly is linked; anything else stays an embedded, editable table.
use super::{
    CadApp,
    datalinkdlg::{read_book, unique_range},
};
use cadcraft_engine::{
    cmd::clipboard::{self, rich::PasteAs, xlsx},
    doc::{EntityKind, Handle, Table},
};
use std::path::{Path, PathBuf};

/// Workbooks ERPCons Sheets and ERPCons Office list as recent, most recent first in each list.
/// ERPCons Office opens files from its own Open dialog, so its window title (the file name) and
/// these lists are all that say which file is open.
fn recent() -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(dir).join("ERPCons");
    let mut out = Vec::new();
    for (file, keys) in
        [("Office/recent.json", &["pinned", "recent"][..]), ("Office/Sheets/ui.json", &["recent"][..]), ("Sheets/ui.json", &["recent"][..])]
    {
        let file = dir.join(file);
        if !file.metadata().is_ok_and(|m| m.len() < 1_048_576) {
            continue;
        }
        let Some(ui) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        for key in keys {
            out.extend(ui[*key].as_array().into_iter().flatten().take(64).filter_map(|v| v.as_str().map(PathBuf::from)));
        }
    }
    out
}

/// The files a window showing `name` may hold: paths on its command line first, then recent
/// files of that name; local .xlsx files only, each once, in that order.
fn files_named(name: &str, command_line: Vec<PathBuf>, recent: Vec<PathBuf>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in command_line.into_iter().chain(recent) {
        if local(&p)
            && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))
            && let Some(s) = p.to_str()
            && !out.iter().any(|x| x.eq_ignore_ascii_case(s))
        {
            out.push(s.to_string());
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

/// A workbook this session linked or ERPCons Sheets lists as recent (the live ERPCons check).
#[cfg(test)]
pub fn trusted(app: &CadApp, path: &str) -> bool {
    let p = Path::new(path);
    local(p) && (app.sheet_paths.contains(p) || recent().iter().any(|x| x == p))
}

fn local(p: &Path) -> bool {
    let Some(s) = p.to_str() else { return false };
    let b = s.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'/' | b'\\')
        && !s[2..].contains(':')
        && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xlsx"))
        && cadcraft_engine::doc_path::resolve(s, None).is_ok()
}

/// A workbook window of ERPCons Sheets or ERPCons Office: the files it may show (see
/// [`files_named`]; the saved content decides which) and its process.
struct Window {
    files: Vec<String>,
    pid: u32,
}

/// The title of an ERPCons window → the workbook's file name (`Tiến độ.xlsx — ERPCons Sheets`,
/// `* Tiến độ.xlsx`, `Tiến độ.xlsx`).
fn title_file(title: &str) -> Option<&str> {
    let name = title.split(" — ").next()?.trim().trim_start_matches(['*', '●']).trim();
    name.to_ascii_lowercase().ends_with(".xlsx").then_some(name)
}

#[cfg(windows)]
fn windows() -> Vec<Window> {
    use std::{os::windows::process::CommandExt, process::Command};
    // Static script, with no clipboard, drawing or file content in the command: only the
    // installed ERPCons executables (wherever they are installed), their window titles and the
    // files on their command lines.
    const SCRIPT: &str = r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$exes=@($env:UBOT_SHEET_EXE,$env:UBOT_OFFICE_EXE) | Where-Object {$_}
foreach($app in Get-Process -Name sheetsErpcons,officeErpcons -ErrorAction SilentlyContinue){
 if(-not ($exes -contains $app.Path) -or -not $app.MainWindowTitle){continue}
 $line=(Get-CimInstance -ClassName Win32_Process -Filter ('ProcessId='+$app.Id) -Property CommandLine -ErrorAction SilentlyContinue).CommandLine
 $paths=@([regex]::Matches([string]$line,'"([^"]+)"|[^\s"]+') | ForEach-Object {$_.Value.Trim('"')} | Where-Object {$_ -match '^[A-Za-z]:\\'})
 [pscustomobject]@{title=$app.MainWindowTitle;paths=$paths;pid=$app.Id} | ConvertTo-Json -Compress
}"#;
    let sheets = crate::sheetapp::sheets();
    let office = crate::sheetapp::office();
    if sheets.is_none() && office.is_none() {
        return Vec::new();
    }
    let Some(root) = std::env::var_os("SystemRoot") else { return Vec::new() };
    let ps = PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    if !ps.is_absolute() {
        return Vec::new();
    }
    let mut cmd = Command::new(ps);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT]).creation_flags(0x08000000);
    if let Some(p) = sheets {
        cmd.env("UBOT_SHEET_EXE", p);
    }
    if let Some(p) = office {
        cmd.env("UBOT_OFFICE_EXE", p);
    }
    let Ok(output) = cmd.output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&output.stdout);
    let recent = recent();
    text.lines()
        .filter(|x| !x.trim().is_empty())
        .take(16)
        .filter_map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).ok()?;
            let name = title_file(row["title"].as_str()?)?;
            let paths: Vec<PathBuf> = match &row["paths"] {
                serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(PathBuf::from)).collect(),
                serde_json::Value::String(s) => vec![PathBuf::from(s)],
                _ => Vec::new(),
            };
            let files = files_named(name, paths, recent.clone());
            let pid = u32::try_from(row["pid"].as_u64()?).ok()?;
            (!files.is_empty()).then_some(Window { files, pid })
        })
        .collect()
}

#[cfg(not(windows))]
fn windows() -> Vec<Window> {
    Vec::new()
}

/// Activating an existing window keeps its unsaved edits intact.
#[cfg(windows)]
pub fn focus_existing(path: &Path) -> bool {
    use std::{os::windows::process::CommandExt, process::Command};
    let Some(pid) = windows().into_iter().find(|w| w.files.iter().any(|f| Path::new(f) == path)).map(|w| w.pid) else {
        return false;
    };
    let Some(dir) = std::env::var_os("SystemRoot") else { return false };
    let ps = PathBuf::from(dir).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    ps.is_absolute()
        && Command::new(ps)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "if(-not (New-Object -ComObject WScript.Shell).AppActivate([int]$env:UBOT_SHEET_PID)){exit 1}",
            ])
            .env("UBOT_SHEET_PID", pid.to_string())
            .creation_flags(0x08000000)
            .status()
            .is_ok_and(|s| s.success())
}
#[cfg(not(windows))]
pub fn focus_existing(_: &Path) -> bool {
    false
}

fn identify(bytes: &[u8], t: &Table) -> Option<xlsx::Opened> {
    let names = xlsx::sheet_names(bytes).ok()?;
    let visible: Vec<_> = names.into_iter().filter(|(_, hidden)| !*hidden).collect();
    if visible.len() > 16 || bytes.len().saturating_mul(visible.len()) > 64 * 1024 * 1024 {
        return None;
    }
    let mut matched = None;
    for (name, _) in visible {
        let sheet = match xlsx::read(bytes, Some(&name), None) {
            Ok(o) => o,
            Err(e) if e == format!("sheet \"{name}\" is empty") => continue,
            Err(_) => return None,
        };
        let Some(range) = unique_range(&sheet, t).ok()? else { continue };
        if matched.is_some() {
            return None;
        }
        matched = Some((name, range));
    }
    let (name, range) = matched?;
    let selection = xlsx::read(bytes, Some(&name), Some(&range)).ok()?;
    if selection.table.truncated
        || !selection.missing_results.is_empty()
        || selection.table.rows() != t.cells.len()
        || selection.table.cols() != t.col_widths.len()
    {
        return None;
    }
    Some(selection)
}

/// Whether a pasted table may be linked to the workbook it came from.
fn linkable(t: &Table) -> bool {
    t.data_link.is_none() && t.style.starts_with("Excel ") && t.cells.iter().flatten().filter(|v| !v.text.trim().is_empty()).take(2).count() >= 2
}

fn candidate(t: &Table) -> Option<(String, xlsx::Opened)> {
    if !linkable(t) {
        return None;
    }
    // The first file of an open window whose saved content holds exactly these cells (several
    // recent files may share the window's name).
    windows().into_iter().flat_map(|w| w.files).find_map(|path| {
        let source = identify(&read_book(&path).ok()?, t)?;
        Some((path, source))
    })
}

pub fn existing(app: &CadApp, h: Handle) -> Option<(String, xlsx::Opened)> {
    let EntityKind::Table(t) = &app.session.doc().ok()?.entity(h)?.kind else { return None };
    candidate(t)
}

pub fn attach(app: &mut CadApp) {
    if !cfg!(windows) || app.session.sheet_paste.paste_as != PasteAs::Table || app.session.sheet_source.is_none() {
        return;
    }
    let [e] = app.session.clipboard.as_slice() else { return };
    let EntityKind::Table(t) = &e.kind else { return };
    // The workbook open in ERPCons Sheets, else the saved workbook Excel copied from (its
    // `SourceURL`), when it holds exactly these cells.
    let excel = || {
        if !linkable(t) {
            return None;
        }
        let (text, html) = app.session.sheet_source.as_ref()?;
        let path = clipboard::rich::from_clipboard(text, html.as_deref()).source_file?;
        if !local(Path::new(&path)) {
            return None;
        }
        match read_book(&path).ok().and_then(|bytes| identify(&bytes, t)) {
            Some(book) => Some(Ok((path, book))),
            None => Some(Err(path)),
        }
    };
    let found = match candidate(t) {
        Some(found) => Some(Ok(found)),
        None => excel(),
    };
    if let Some(Err(path)) = &found {
        let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        app.session.echo(crate::tf!(
            "The cells differ from the saved {file}: save it in Excel and paste again to link it. The table is editable here.",
            file = name
        ));
        return;
    }
    if let Some(Ok((path, book))) = found {
        let name = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let target = format!("{} · {}!{}", name, book.sheet, book.range);
        if clipboard::load_linked_range(&mut app.session, path.clone(), book) {
            app.sheet_paths.insert(path.into());
            app.session.echo(crate::tf!("Linked {target}. Double-click a cell to edit it or open the workbook.", target = target));
            return;
        }
    }
    app.session.echo(crate::tl!("No unique open workbook match. Double-click to link manually.").to_string());
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unreachable)]
mod tests {
    use super::*;
    use cadcraft_engine::{
        Session,
        cmd::clipboard::xlsx_write::{Out, workbook},
    };
    use serde_json::json;

    fn app_with(text: &str, html: Option<&str>) -> CadApp {
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        assert!(clipboard::load_sheet_text(&mut app.session, text, html));
        app
    }

    fn pending(app: &CadApp) -> &Table {
        let EntityKind::Table(t) = &app.session.clipboard[0].kind else { unreachable!() };
        t
    }
    /// 16/12: ERPCons Office shows only the file name in its title and opens files from its own
    /// dialog; four recent files had the same name. Every one is tried, command line first.
    #[test]
    fn office_window_titles_and_same_named_recent_files() {
        assert_eq!(title_file("ke-hoach-phan-cong-thang-12-2026.xlsx"), Some("ke-hoach-phan-cong-thang-12-2026.xlsx"));
        assert_eq!(title_file("Tiến độ.xlsx — ERPCons Sheets"), Some("Tiến độ.xlsx"));
        assert_eq!(title_file("* Tiến độ.XLSX"), Some("Tiến độ.XLSX"));
        assert_eq!(title_file("Báo cáo.docx"), None);
        assert_eq!(title_file("ERPCons Office"), None);
        let name = "ke-hoach.xlsx";
        let recent = vec![
            PathBuf::from("C:/Downloads/a/ke-hoach.xlsx"),
            PathBuf::from("C:/Downloads/khac.xlsx"),
            PathBuf::from("C:/Downloads/b/KE-HOACH.xlsx"),
            PathBuf::from("C:/Downloads/a/ke-hoach.xlsx"),
            PathBuf::from("//server/share/ke-hoach.xlsx"),
        ];
        let files = files_named(name, vec![PathBuf::from("D:/mo-tu-dong-lenh/ke-hoach.xlsx")], recent);
        assert_eq!(files, ["D:/mo-tu-dong-lenh/ke-hoach.xlsx", "C:/Downloads/a/ke-hoach.xlsx", "C:/Downloads/b/KE-HOACH.xlsx"]);
    }

    #[test]
    fn locale_aware_match_and_link_share_the_paste_undo() {
        let row = vec![Out::Text("1.1".into()), Out::Text("Tầng 1".into()), Out::Num(123.1)];
        let bytes = workbook("Area", &["No".into(), "Floor".into(), "Area".into()], std::slice::from_ref(&row));
        let mut app = app_with("Tầng 1\t123,1\r\n", None);
        let book = identify(&bytes, pending(&app)).unwrap();
        assert_eq!(book.range, "B2:C2");
        assert!(identify(&workbook("Area", &[], &[row.clone(), row]), pending(&app)).is_none());
        assert!(identify(&bytes, pending(&app_with("1,1\tTầng 1\r\n", None))).is_none());
        assert!(clipboard::load_linked_range(&mut app.session, "source.xlsx".into(), book));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let d = app.session.doc().unwrap();
        let EntityKind::Table(t) = &d.model.iter().next().unwrap().kind else { unreachable!() };
        let l = t.data_link.as_ref().unwrap();
        assert_eq!((l.sheet.as_deref(), l.range.as_deref()), (Some("Area"), Some("B2:C2")));
        app.session.cmdline("U").unwrap();
        assert_eq!(app.session.doc().unwrap().model.iter().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs a saved workbook open in ERPCons and a matching clipboard sample"]
    fn live_erpcons_selection() {
        let file = std::env::var("UBOT_QA_SHEET").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let html = std::fs::read_to_string(format!("{file}.html")).ok();
        let mut app = app_with(&text, html.as_deref());
        let path = windows().into_iter().next().unwrap().files[0].clone();
        let expected = std::env::var("UBOT_QA_RANGE").unwrap();
        let before = pending(&app);
        assert!(before.style.starts_with("Excel "));
        let (name, o) = candidate(before).unwrap();
        assert_eq!(name, path);
        assert_eq!(o.range, expected);
        attach(&mut app);
        assert!(trusted(&app, &path));
        app.session.execute("pasteclip", &json!({"at":[0,0]})).unwrap();
        let d = app.session.doc().unwrap();
        let EntityKind::Table(t) = &d.model.iter().next().unwrap().kind else { unreachable!() };
        let link = t.data_link.as_ref().unwrap();
        assert_eq!(link.path, path);
        assert_eq!(link.range.as_deref(), Some(expected.as_str()));
        println!("ERPCons: {:?} {:?}, {} x {}", link.sheet, link.range, t.cells.len(), t.col_widths.len());
        let result = app.session.execute("datalinkupdate", &json!({})).unwrap();
        assert_eq!(result["updated"], 1);
    }
}
