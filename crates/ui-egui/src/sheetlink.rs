//! Link pasted cells to the workbook they came from: the one open in ERPCons Sheets, or the saved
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

fn recent() -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("APPDATA") else { return Vec::new() };
    let file = PathBuf::from(dir).join("ERPCons/Sheets/ui.json");
    if !file.metadata().is_ok_and(|m| m.len() < 1_048_576) {
        return Vec::new();
    }
    let Some(ui) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return Vec::new() };
    ui["recent"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(PathBuf::from)).collect()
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

#[cfg(windows)]
fn active_window() -> Option<(String, u32)> {
    use std::{os::windows::process::CommandExt, process::Command};
    // Static script, with no clipboard, drawing or file content in the command.
    // Only the installed ERPCons executable (wherever it is installed) and its displayed
    // workbook count.
    const SCRIPT: &str = r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$exe=$env:UBOT_SHEET_EXE
foreach($app in Get-Process -Name sheetsErpcons -ErrorAction SilentlyContinue){
 if($app.Path -ne $exe -or -not $app.MainWindowTitle){continue}
 $name=($app.MainWindowTitle -split ' — ERPCons Sheets$')[0].Trim()
 if($name -notlike '*.xlsx'){continue}
 $line=(Get-WmiObject -Class Win32_Process -Filter ('ProcessId='+$app.Id) -Property CommandLine -ErrorAction SilentlyContinue).CommandLine
 $paths=@([regex]::Matches($line,'"([^"]+)"|[^\s"]+') | ForEach-Object {$_.Value.Trim('"')} | Where-Object {$_ -match '^[A-Za-z]:\\' -and [IO.Path]::GetFileName($_) -eq $name})
 [pscustomobject]@{name=$name;paths=$paths;pid=$app.Id} | ConvertTo-Json -Compress
}"#;
    let exe = crate::sheetapp::sheets()?;
    let ps = PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    if !ps.is_absolute() {
        return None;
    }
    let output = Command::new(ps)
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("UBOT_SHEET_EXE", exe)
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let mut windows = text.lines().filter(|x| !x.trim().is_empty());
    let row: serde_json::Value = serde_json::from_str(windows.next()?).ok()?;
    if windows.next().is_some() {
        return None;
    }
    let name = row["name"].as_str()?;
    let mut candidates: Vec<PathBuf> = row["paths"].as_array()?.iter().filter_map(|v| v.as_str().map(PathBuf::from)).collect();
    candidates.extend(recent().into_iter().filter(|p| p.file_name().is_some_and(|n| n == name)));
    candidates.retain(|p| local(p) && p.file_name().is_some_and(|n| n == name));
    candidates.sort();
    candidates.dedup();
    if candidates.len() != 1 {
        return None;
    }
    let id = u32::try_from(row["pid"].as_u64()?).ok()?;
    Some((candidates.pop()?.into_os_string().into_string().ok()?, id))
}

#[cfg(not(windows))]
fn active_window() -> Option<(String, u32)> {
    None
}

/// Activating an existing window keeps its unsaved edits intact.
#[cfg(windows)]
pub fn focus_existing(path: &Path) -> bool {
    use std::{os::windows::process::CommandExt, process::Command};
    let Some((active, pid)) = active_window() else { return false };
    if Path::new(&active) != path {
        return false;
    }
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
    let (path, _) = active_window()?;
    let source = identify(&read_book(&path).ok()?, t)?;
    Some((path, source))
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
#[allow(clippy::unwrap_used)]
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
        let (path, _) = active_window().unwrap();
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
