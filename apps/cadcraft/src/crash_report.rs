//! Crash reports kept on the user's computer (Master V3 review, V3-OB-01).
//!
//! "The longer it runs, the more it lags" and random closures need evidence a developer can read.
//! A panic writes a short text report into `<settings>/reports/` (what panicked, where, the stack,
//! the version and system) with the user's home folder replaced by `%USERPROFILE%`. Nothing is
//! sent: at the next start, when the previous run did not end normally, UbotCAD says where the
//! report is and the user decides whether to attach it to a bug report.
//!
//! A run that ends normally removes `running.flag`; a flag found at start means the last run
//! ended some other way (a panic, the driver, the task manager). Panics caught by the engine's
//! guard also leave a report (the drawing was restored, but the fault is real), without a notice.
//! Native crashes (a graphics driver) leave no panic; the installer asks Windows Error Reporting
//! to keep a minidump of UbotCAD.exe under `%LOCALAPPDATA%\CrashDumps` instead (cadcraft.wxs).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Report file names start with this.
pub const PREFIX: &str = "crash-";
/// Present while UbotCAD runs.
pub const RUNNING: &str = "running.flag";
/// Reports kept (the oldest go first).
pub const KEEP: usize = 10;
/// Reports one run writes at most (a panic in a loop must not fill the disk).
pub const MAX_PER_RUN: usize = 5;
/// Longest panic message kept.
const MAX_MESSAGE: usize = 4_000;
/// Longest stack kept.
const MAX_STACK: usize = 32_000;

static WRITTEN: AtomicUsize = AtomicUsize::new(0);

/// `text` with the user's home folder written as `%USERPROFILE%` (any letter case), so a report
/// does not carry the account name in its paths.
pub fn redact(text: &str, home: Option<&str>) -> String {
    let Some(home) = home.map(|h| h.trim_end_matches(['\\', '/'])).filter(|h| h.len() > 3) else { return text.to_string() };
    let lower_text = text.to_lowercase();
    let lower_home = home.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; then only exact matches are replaced.
    if lower_text.len() != text.len() || lower_home.len() != home.len() {
        return text.replace(home, "%USERPROFILE%");
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower_text.get(at..).and_then(|rest| rest.find(&lower_home)) {
        let start = at + found;
        out.push_str(text.get(at..start).unwrap_or(""));
        out.push_str("%USERPROFILE%");
        at = start + home.len();
    }
    out.push_str(text.get(at..).unwrap_or(""));
    out
}

fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}

/// The report's text.
pub fn report(version: &str, when: &str, thread: &str, message: &str, location: &str, stack: &str, home: Option<&str>) -> String {
    let body = format!(
        "UbotCAD crash report\nversion: {version}\ntime (UTC): {when}\nsystem: {} {}\nthread: {thread}\nlocation: {location}\nmessage: {}\n\nstack:\n{}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cut(message, MAX_MESSAGE),
        cut(stack, MAX_STACK),
    );
    redact(&body, home)
}

/// The home folder to hide in reports.
fn home() -> Option<String> {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).ok().filter(|h| !h.is_empty())
}

/// Keeps the newest [`KEEP`] reports in `dir`.
pub fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut reports: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    reports.sort();
    let extra = reports.len().saturating_sub(KEEP);
    for (_, path) in reports.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
}

/// Writes reports of panics into `dir`, then lets the previous hook print as before.
pub fn install(dir: PathBuf, version: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if WRITTEN.fetch_add(1, Ordering::Relaxed) < MAX_PER_RUN {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "(no message)".to_string());
            let location = info.location().map_or_else(|| "unknown".to_string(), |l| format!("{}:{}", l.file(), l.line()));
            let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
            let stack = std::backtrace::Backtrace::force_capture().to_string();
            let now = std::time::SystemTime::now();
            let when = crate::logging::timestamp(now);
            let text = report(version, &when, &thread, &message, &location, &stack, home().as_deref());
            let stamp: String = when.chars().filter(char::is_ascii_digit).collect();
            let path = dir.join(format!("{PREFIX}{stamp}.txt"));
            if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, text)).is_ok() {
                log::error!("panic at {location}: report saved as {}", path.display());
                prune(&dir);
            }
        }
        previous(info);
    }));
}

/// Marks this run as started and returns the newest report when the previous run did not end
/// normally (its flag is still there and a report is newer than it).
pub fn begin_run(dir: &Path) -> Option<PathBuf> {
    let flag = dir.join(RUNNING);
    let unclean = std::fs::metadata(&flag).and_then(|m| m.modified()).ok();
    let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&flag, b"UbotCAD is running\n"));
    let since = unclean?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(t, _)| *t >= since)
        .max()
        .map(|(_, p)| p)
}

/// A normal exit.
pub fn end_run(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(RUNNING));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_hidden_in_any_case() {
        let text = r"panicked at C:\Users\Nguyen Van A\Desktop\x.dwg and c:\users\nguyen van a\y";
        let out = redact(text, Some(r"C:\Users\Nguyen Van A\"));
        assert_eq!(out, r"panicked at %USERPROFILE%\Desktop\x.dwg and %USERPROFILE%\y");
        assert_eq!(redact("no path", Some(r"C:\Users\A")), "no path");
        assert_eq!(redact("C:\\x", None), "C:\\x");
        assert_eq!(redact("C:\\x", Some("C:")), "C:\\x");
    }

    #[test]
    fn a_report_is_bounded_and_redacted() {
        let long = "x".repeat(MAX_MESSAGE * 3);
        let r = report("0.10.60", "2026-12-11T00:00:00.000Z", "main", &long, "src/a.rs:1", "stack", Some("/home/hao"));
        assert!(r.len() < MAX_MESSAGE + 1_000);
        let r = report("0.10.60", "t", "main", "open /home/hao/a.dwg", "src/a.rs:1", "", Some("/home/hao"));
        assert!(r.contains("open %USERPROFILE%/a.dwg") && r.contains("version: 0.10.60"));
    }

    #[test]
    fn an_unclean_run_points_at_its_report() {
        let dir = std::env::temp_dir().join(format!("ubotcad-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(begin_run(&dir), None, "first start");
        end_run(&dir);
        assert_eq!(begin_run(&dir), None, "clean exit before");
        // This run "crashes": the flag stays and a report is written.
        let report = dir.join(format!("{PREFIX}1.txt"));
        std::fs::write(&report, "r").unwrap_or_default();
        assert_eq!(begin_run(&dir), Some(report));
        for i in 0..KEEP + 3 {
            std::fs::write(dir.join(format!("{PREFIX}9{i:02}.txt")), "r").unwrap_or_default();
        }
        prune(&dir);
        let left = std::fs::read_dir(&dir).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX)).count()).unwrap_or(0);
        assert_eq!(left, KEEP);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
